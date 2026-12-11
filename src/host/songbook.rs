//! The songbook: the whole library as a printable PDF or a web page (for a
//! tablet at the booth), so singers can pick songs with no phone and no
//! connection. Each song shows its number - the short, stable number the
//! library gives it - which is what goes on a request slip.
//!
//! - By artist (A-Z dividers, artist headings), and/or by title.
//! - Optional request slips: a page of cut-out slips (name, song number,
//!   artist, title) for the paper way of taking requests.
//! - The web page has a search box and A-Z links, and prints too.

use super::pdf::{Doc, Pen, Weight};
use super::worker::LibraryIndex;
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    #[default]
    Artist,
    Title,
    Both,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Paper {
    #[default]
    Letter,
    A4,
}

impl Paper {
    /// Width and height in points.
    pub fn size(self) -> (f32, f32) {
        match self {
            Paper::Letter => (612.0, 792.0),
            Paper::A4 => (595.28, 841.89),
        }
    }
}

/// Songbook settings (remembered between exports).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SongbookPrefs {
    /// Shown on top ("Friday Karaoke at The Anchor").
    pub title: String,
    pub order: Order,
    pub paper: Paper,
    /// Show disc IDs (SC8001-05...) next to titles.
    pub disc_ids: bool,
    /// Add a page of request slips.
    pub slips: bool,
}

impl Default for SongbookPrefs {
    fn default() -> Self {
        SongbookPrefs {
            title: "Karaoke Songbook".into(),
            order: Order::Artist,
            paper: Paper::Letter,
            disc_ids: true,
            slips: true,
        }
    }
}

/// One line of the book.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub number: u32,
    pub artist: String,
    pub title: String,
    pub disc_id: Option<String>,
    sort_artist: String,
    sort_title: String,
}

const NO_ARTIST: &str = "(No artist)";

/// "the beatles" sorts as "beatles": nobody looks for them under T.
fn sort_key(folded: &str) -> String {
    let s = folded.trim();
    s.strip_prefix("the ").unwrap_or(s).to_string()
}

/// The section letter for a sort key: A-Z, or # for anything else.
fn letter(key: &str) -> char {
    match key.chars().next() {
        Some(c) if c.is_ascii_alphabetic() => c.to_ascii_uppercase(),
        _ => '#',
    }
}

/// Sorts '#' (numbers, symbols) before A.
fn letter_rank(c: char) -> u32 {
    if c == '#' {
        0
    } else {
        c as u32
    }
}

/// The songs to list: each song once (a duplicate's other copies are left
/// out, see `worker::mark_copies`).
pub fn entries(index: &LibraryIndex) -> Vec<Entry> {
    index
        .songs
        .iter()
        .filter(|s| s.listed())
        .map(|s| Entry {
            number: s.number,
            artist: s.artist.trim().to_string(),
            title: s.title.trim().to_string(),
            disc_id: s.disc_id.clone().filter(|d| !d.trim().is_empty()),
            sort_artist: sort_key(&s.sort_artist),
            sort_title: sort_key(&s.sort_title),
        })
        .collect()
}

/// Artists A-Z (songs without an artist last), titles A-Z within each.
fn by_artist(entries: &[Entry]) -> Vec<&Entry> {
    let mut v: Vec<&Entry> = entries.iter().collect();
    v.sort_by(|a, b| {
        let ka = (
            a.artist.is_empty(),
            letter_rank(letter(&a.sort_artist)),
            &a.sort_artist,
            &a.artist,
        );
        let kb = (
            b.artist.is_empty(),
            letter_rank(letter(&b.sort_artist)),
            &b.sort_artist,
            &b.artist,
        );
        ka.cmp(&kb)
            .then_with(|| (&a.sort_title, a.number).cmp(&(&b.sort_title, b.number)))
    });
    v
}

fn by_title(entries: &[Entry]) -> Vec<&Entry> {
    let mut v: Vec<&Entry> = entries.iter().collect();
    v.sort_by(|a, b| {
        (
            letter_rank(letter(&a.sort_title)),
            &a.sort_title,
            &a.sort_artist,
            a.number,
        )
            .cmp(&(
                letter_rank(letter(&b.sort_title)),
                &b.sort_title,
                &b.sort_artist,
                b.number,
            ))
    });
    v
}

fn artist_name(e: &Entry) -> &str {
    if e.artist.is_empty() {
        NO_ARTIST
    } else {
        &e.artist
    }
}

fn songs_count(n: usize) -> String {
    let mut digits = n.to_string();
    let mut i = digits.len() as isize - 3;
    while i > 0 {
        digits.insert(i as usize, ',');
        i -= 3;
    }
    format!("{digits} song{}", if n == 1 { "" } else { "s" })
}

const HOW_TO: &str = "To sing: write your name and the song number on a request slip and \
                      hand it to the host.";

// ---------------------------------------------------------------- PDF ---

const MARGIN: f32 = 36.0;
const GUTTER: f32 = 20.0;
const HEAD: f32 = 26.0; // running header height
const FOOT: f32 = 22.0;
const LINE: f32 = 11.0;
const SONG_SIZE: f32 = 8.5;
const ARTIST_SIZE: f32 = 9.2;
const LETTER_SIZE: f32 = 13.0;

/// Lays out lines into two columns, page after page.
struct Columns<'a> {
    doc: &'a mut Doc,
    title: String,
    col: usize,
    y: f32,
    top: f32,
    /// Section letters on this page, for the running header.
    letters: Vec<char>,
    section: String,
}

impl<'a> Columns<'a> {
    fn col_width(&self) -> f32 {
        (self.doc.width - 2.0 * MARGIN - GUTTER) / 2.0
    }

    fn x(&self) -> f32 {
        MARGIN + self.col as f32 * (self.col_width() + GUTTER)
    }

    fn bottom(&self) -> f32 {
        self.doc.height - MARGIN - FOOT
    }

    fn start_page(&mut self, first_top: Option<f32>) {
        self.finish_page();
        self.doc.new_page();
        self.col = 0;
        self.letters.clear();
        self.top = first_top.unwrap_or(MARGIN + HEAD);
        self.y = self.top;
    }

    /// Header and footer of the page just filled.
    fn finish_page(&mut self) {
        let pages = self.doc.page_count();
        if pages == 0 {
            return;
        }
        let w = self.doc.width;
        let foot_y = self.doc.height - MARGIN + 4.0;
        let num = format!("{pages}");
        let nw = self.doc.width_of(Weight::Regular, 8.0, &num);
        self.doc
            .text(Weight::Regular, 8.0, (w - nw) / 2.0, foot_y, 0.45, &num);
        // The first page has its own big title instead of a header.
        if self.top > MARGIN + HEAD + 1.0 {
            return;
        }
        let head_y = MARGIN + 10.0;
        let title = self.doc.fit(Weight::Bold, 9.0, &self.title, w * 0.5);
        self.doc
            .text(Weight::Bold, 9.0, MARGIN, head_y, 0.2, &title);
        let mut right = self.section.clone();
        if let (Some(a), Some(b)) = (self.letters.first(), self.letters.last()) {
            right = if a == b {
                format!("{right} · {a}")
            } else {
                format!("{right} · {a}–{b}")
            };
        }
        let rw = self.doc.width_of(Weight::Regular, 9.0, &right);
        self.doc
            .text(Weight::Regular, 9.0, w - MARGIN - rw, head_y, 0.35, &right);
        self.doc.line(
            MARGIN,
            head_y + 5.0,
            w - MARGIN,
            head_y + 5.0,
            Pen {
                width: 0.6,
                gray: 0.6,
                dashed: false,
            },
        );
    }

    /// Room for `h` more points in this column? If not, moves on (next
    /// column or page). Returns true if it moved.
    fn need(&mut self, h: f32) -> bool {
        if self.y + h <= self.bottom() {
            return false;
        }
        if self.col == 0 {
            self.col = 1;
            self.y = self.top;
        } else {
            self.start_page(None);
        }
        true
    }

    fn note_letter(&mut self, c: char) {
        if self.letters.last() != Some(&c) {
            self.letters.push(c);
        }
    }

    /// A big section letter with a rule under it.
    fn letter(&mut self, c: char) {
        self.need(LETTER_SIZE + LINE * 3.0);
        if self.y > self.top + 1.0 {
            self.y += 6.0;
        }
        self.note_letter(c);
        let x = self.x();
        let w = self.col_width();
        self.y += LETTER_SIZE;
        self.doc
            .text(Weight::Bold, LETTER_SIZE, x, self.y, 0.0, &c.to_string());
        self.doc.line(
            x,
            self.y + 3.0,
            x + w,
            self.y + 3.0,
            Pen {
                width: 0.8,
                gray: 0.0,
                dashed: false,
            },
        );
        self.y += 7.0;
    }

    fn heading(&mut self, text: &str, cont: bool) {
        let x = self.x();
        let w = self.col_width();
        let t = if cont {
            format!("{text} (continued)")
        } else {
            text.to_string()
        };
        let t = self.doc.fit(Weight::Bold, ARTIST_SIZE, &t, w);
        self.y += LINE + 1.5;
        self.doc.text(Weight::Bold, ARTIST_SIZE, x, self.y, 0.0, &t);
    }

    /// One song line: number (right-aligned), text, grey disc ID on the
    /// right if there's room.
    fn song(&mut self, number: u32, text: &str, disc: Option<&str>) {
        let x = self.x();
        let w = self.col_width();
        let num_w = self.doc.width_of(Weight::Regular, SONG_SIZE, "000000");
        let num = number.to_string();
        let nw = self.doc.width_of(Weight::Bold, SONG_SIZE, &num);
        self.y += LINE;
        self.doc
            .text(Weight::Bold, SONG_SIZE, x + num_w - nw, self.y, 0.25, &num);
        let tx = x + num_w + 6.0;
        let mut room = x + w - tx;
        if let Some(d) = disc {
            let dw = self.doc.width_of(Weight::Regular, 7.0, d);
            let tw = self.doc.width_of(Weight::Regular, SONG_SIZE, text);
            // The disc ID only if the title still gets most of the line.
            if dw + 8.0 < room * 0.45 || tw + dw + 8.0 <= room {
                self.doc
                    .text(Weight::Regular, 7.0, x + w - dw, self.y, 0.5, d);
                room -= dw + 8.0;
            }
        }
        let t = self.doc.fit(Weight::Regular, SONG_SIZE, text, room);
        self.doc
            .text(Weight::Regular, SONG_SIZE, tx, self.y, 0.0, &t);
    }
}

pub fn pdf(entries: &[Entry], prefs: &SongbookPrefs) -> Vec<u8> {
    let (w, h) = prefs.paper.size();
    let title = if prefs.title.trim().is_empty() {
        SongbookPrefs::default().title
    } else {
        prefs.title.trim().to_string()
    };
    let mut doc = Doc::new(w, h, &title);
    // Cover lines on the first page, then the songs.
    doc.new_page();
    let mut y = MARGIN + 24.0;
    let t = doc.fit(Weight::Bold, 24.0, &title, w - 2.0 * MARGIN);
    doc.text(Weight::Bold, 24.0, MARGIN, y, 0.0, &t);
    y += 18.0;
    doc.text(
        Weight::Regular,
        10.0,
        MARGIN,
        y,
        0.35,
        &songs_count(entries.len()),
    );
    if prefs.slips {
        y += 14.0;
        let how = doc.fit(Weight::Regular, 10.0, HOW_TO, w - 2.0 * MARGIN);
        doc.text(Weight::Regular, 10.0, MARGIN, y, 0.2, &how);
    }
    y += 10.0;
    doc.line(
        MARGIN,
        y,
        w - MARGIN,
        y,
        Pen {
            width: 0.8,
            gray: 0.0,
            dashed: false,
        },
    );
    let first_top = y + 4.0;

    let mut cols = Columns {
        doc: &mut doc,
        title: title.clone(),
        col: 0,
        y: first_top,
        top: first_top,
        letters: Vec::new(),
        section: String::new(),
    };
    let disc = |e: &Entry| {
        if prefs.disc_ids {
            e.disc_id.clone()
        } else {
            None
        }
    };
    let sections: &[Order] = match prefs.order {
        Order::Artist => &[Order::Artist],
        Order::Title => &[Order::Title],
        Order::Both => &[Order::Artist, Order::Title],
    };
    for (si, section) in sections.iter().enumerate() {
        if si > 0 {
            cols.start_page(None);
        }
        match section {
            Order::Artist => {
                cols.section = "By artist".into();
                let mut cur_letter = None;
                let mut cur_artist: Option<&str> = None;
                for e in by_artist(entries) {
                    let l = if e.artist.is_empty() {
                        '?'
                    } else {
                        letter(&e.sort_artist)
                    };
                    if cur_letter != Some(l) {
                        cur_letter = Some(l);
                        cur_artist = None;
                        cols.letter(l);
                    }
                    let name = artist_name(e);
                    if cur_artist != Some(name) {
                        cur_artist = Some(name);
                        // Heading plus at least two songs together.
                        cols.need(LINE * 3.0 + 1.5);
                        cols.heading(name, false);
                    } else if cols.need(LINE) {
                        cols.note_letter(l);
                        cols.heading(name, true);
                    }
                    cols.note_letter(l);
                    cols.song(e.number, &e.title, disc(e).as_deref());
                }
            }
            Order::Title | Order::Both => {
                cols.section = "By title".into();
                let mut cur_letter = None;
                for e in by_title(entries) {
                    let l = letter(&e.sort_title);
                    if cur_letter != Some(l) {
                        cur_letter = Some(l);
                        cols.letter(l);
                    }
                    cols.need(LINE);
                    cols.note_letter(l);
                    let text = if e.artist.is_empty() {
                        e.title.clone()
                    } else {
                        format!("{} – {}", e.title, e.artist)
                    };
                    cols.song(e.number, &text, disc(e).as_deref());
                }
            }
        }
    }
    cols.finish_page();
    if prefs.slips {
        slips_page(&mut doc, &title);
    }
    doc.finish()
}

/// A page of 8 request slips (2 x 4) with dashed cut lines.
fn slips_page(doc: &mut Doc, title: &str) {
    doc.new_page();
    let (w, h) = (doc.width, doc.height);
    let (cols, rows) = (2, 4);
    let sw = (w - 2.0 * MARGIN) / cols as f32;
    let sh = (h - 2.0 * MARGIN) / rows as f32;
    for c in 1..cols {
        let x = MARGIN + c as f32 * sw;
        doc.line(
            x,
            MARGIN,
            x,
            h - MARGIN,
            Pen {
                width: 0.6,
                gray: 0.55,
                dashed: true,
            },
        );
    }
    for r in 1..rows {
        let y = MARGIN + r as f32 * sh;
        doc.line(
            MARGIN,
            y,
            w - MARGIN,
            y,
            Pen {
                width: 0.6,
                gray: 0.55,
                dashed: true,
            },
        );
    }
    for r in 0..rows {
        for c in 0..cols {
            let x = MARGIN + c as f32 * sw + 14.0;
            let right = MARGIN + (c + 1) as f32 * sw - 14.0;
            let mut y = MARGIN + r as f32 * sh + 26.0;
            doc.text(Weight::Bold, 12.0, x, y, 0.0, "Song request");
            let t = doc.fit(Weight::Regular, 7.5, title, right - x - 90.0);
            let tw = doc.width_of(Weight::Regular, 7.5, &t);
            doc.text(Weight::Regular, 7.5, right - tw, y, 0.5, &t);
            y += 10.0;
            let gap = (sh - 46.0) / 4.0;
            for label in ["Your name", "Song number", "Artist", "Title"] {
                y += gap;
                doc.text(Weight::Regular, 9.0, x, y, 0.25, label);
                let lx = x + doc.width_of(Weight::Regular, 9.0, "Song number") + 8.0;
                doc.line(
                    lx,
                    y + 1.5,
                    right,
                    y + 1.5,
                    Pen {
                        width: 0.5,
                        gray: 0.4,
                        dashed: false,
                    },
                );
            }
        }
    }
}

// ------------------------------------------------------------- window ---

type Outcome = std::sync::Arc<std::sync::Mutex<Option<Result<std::path::PathBuf, String>>>>;

/// The Songbook window: options, Save as PDF / web page, and the result.
#[derive(Default)]
pub struct SongbookWindow {
    pub open: bool,
    /// A save running on its own thread (a big library takes a moment).
    running: Option<Outcome>,
    last: Option<Result<std::path::PathBuf, String>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Pdf,
    Html,
}

/// A file name from the book's title.
fn file_stem(title: &str) -> String {
    let s: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' || c == '-' {
                c
            } else {
                ' '
            }
        })
        .collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.is_empty() {
        "Songbook".into()
    } else {
        s
    }
}

/// Opens a file with the app the system uses for it.
fn open_file(path: &std::path::Path) {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(program).arg(path).spawn();
}

impl SongbookWindow {
    /// Shows the window. Returns true if a setting changed (to save).
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        prefs: &mut SongbookPrefs,
        index: &std::sync::Arc<LibraryIndex>,
    ) -> bool {
        if !self.open {
            return false;
        }
        if let Some(done) = self
            .running
            .as_ref()
            .and_then(|r| r.lock().unwrap_or_else(|e| e.into_inner()).take())
        {
            self.last = Some(done);
            self.running = None;
        }
        let before = prefs.clone();
        let mut save = None;
        let mut open = true;
        egui::Window::new("📚 Songbook")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(
                        "Your whole library to print, or to put on a tablet at the booth. \
                         Singers pick a song and write its number on a request slip.",
                    )
                    .small()
                    .weak(),
                );
                ui.add_space(6.0);
                egui::Grid::new("songbook_opts")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("Title");
                        ui.add(egui::TextEdit::singleline(&mut prefs.title).desired_width(260.0));
                        ui.end_row();
                        ui.label("Songs listed");
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut prefs.order, Order::Artist, "By artist");
                            ui.radio_value(&mut prefs.order, Order::Title, "By title");
                            ui.radio_value(&mut prefs.order, Order::Both, "Both");
                        });
                        ui.end_row();
                        ui.label("Paper");
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut prefs.paper, Paper::Letter, "Letter");
                            ui.radio_value(&mut prefs.paper, Paper::A4, "A4");
                        });
                        ui.end_row();
                        ui.label("");
                        ui.checkbox(&mut prefs.disc_ids, "Show disc IDs");
                        ui.end_row();
                        ui.label("");
                        ui.checkbox(&mut prefs.slips, "Add a page of request slips");
                        ui.end_row();
                    });
                ui.add_space(8.0);
                let n = index.songs.iter().filter(|s| s.listed()).count();
                let busy = self.running.is_some();
                ui.horizontal(|ui| {
                    let can = n > 0 && !busy;
                    if ui
                        .add_enabled(can, egui::Button::new("💾 Save PDF…"))
                        .on_hover_text("To print. Every song, two columns a page.")
                        .clicked()
                    {
                        save = Some(Format::Pdf);
                    }
                    if ui
                        .add_enabled(can, egui::Button::new("💾 Save web page…"))
                        .on_hover_text(
                            "One file that opens in any browser, with a search box - for a \
                             tablet or laptop at the booth. Works offline, and prints too.",
                        )
                        .clicked()
                    {
                        save = Some(Format::Html);
                    }
                    if busy {
                        ui.spinner();
                    }
                });
                if n == 0 {
                    ui.label(egui::RichText::new("No songs in the library yet.").weak());
                } else {
                    ui.label(egui::RichText::new(songs_count(n)).small().weak());
                }
                match &self.last {
                    Some(Ok(path)) => {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(format!("✔ Saved {}", path.display()));
                            if ui.small_button("Open").clicked() {
                                open_file(path);
                            }
                        });
                    }
                    Some(Err(e)) => {
                        ui.colored_label(
                            egui::Color32::from_rgb(230, 120, 90),
                            format!("Couldn't save the songbook: {e}"),
                        );
                    }
                    None => {}
                }
            });
        self.open = open;
        if let Some(format) = save {
            let (ext, kind) = match format {
                Format::Pdf => ("pdf", "PDF"),
                Format::Html => ("html", "Web page"),
            };
            if let Some(path) = rfd::FileDialog::new()
                .set_title("Save the songbook")
                .set_file_name(format!("{}.{ext}", file_stem(&prefs.title)))
                .add_filter(kind, &[ext])
                .save_file()
            {
                let out: Outcome = Default::default();
                self.running = Some(out.clone());
                self.last = None;
                let (index, prefs, ctx) = (index.clone(), prefs.clone(), ctx.clone());
                let _ = std::thread::Builder::new()
                    .name("host-songbook".into())
                    .spawn(move || {
                        let list = entries(&index);
                        let bytes = match format {
                            Format::Pdf => pdf(&list, &prefs),
                            Format::Html => html(&list, &prefs).into_bytes(),
                        };
                        let r = std::fs::write(&path, bytes)
                            .map(|_| path)
                            .map_err(|e| e.to_string());
                        *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
                        ctx.request_repaint();
                    });
            }
        }
        if self.running.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        *prefs != before
    }
}

// ----------------------------------------------------------- web page ---

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            c => o.push(c),
        }
    }
    o
}

/// A self-contained web page (no internet needed): search box, A-Z links,
/// and print styles.
pub fn html(entries: &[Entry], prefs: &SongbookPrefs) -> String {
    let title = if prefs.title.trim().is_empty() {
        SongbookPrefs::default().title
    } else {
        prefs.title.trim().to_string()
    };
    let mut body = String::new();
    let sections: &[Order] = match prefs.order {
        Order::Artist => &[Order::Artist],
        Order::Title => &[Order::Title],
        Order::Both => &[Order::Artist, Order::Title],
    };
    let line = |out: &mut String, e: &Entry, text: &str| {
        let disc = match (&e.disc_id, prefs.disc_ids) {
            (Some(d), true) => format!(r#" <span class="d">{}</span>"#, esc(d)),
            _ => String::new(),
        };
        let _ = write!(
            out,
            r#"<li data-s="{}"><b>{}</b> <span class="t">{}</span>{disc}</li>"#,
            esc(&format!(
                "{} {} {} {}",
                e.number,
                e.artist,
                e.title,
                e.disc_id.as_deref().unwrap_or("")
            )
            .to_lowercase()),
            e.number,
            esc(text)
        );
    };
    let mut nav = String::new();
    for section in sections {
        let (sid, name) = match section {
            Order::Artist => ("a", "By artist"),
            _ => ("t", "By title"),
        };
        let _ = write!(body, r#"<h2 class="sec">{name}</h2>"#);
        let mut letters: Vec<char> = Vec::new();
        let mut open_group = false;
        let mut open_letter = false;
        let close = |body: &mut String, g: &mut bool, l: bool| {
            if *g {
                body.push_str("</ul></div>");
                *g = false;
            }
            if l {
                body.push_str("</div>");
            }
        };
        if *section == Order::Artist {
            let mut cur_letter = None;
            let mut cur_artist: Option<String> = None;
            for e in by_artist(entries) {
                let l = if e.artist.is_empty() {
                    '?'
                } else {
                    letter(&e.sort_artist)
                };
                if cur_letter != Some(l) {
                    close(&mut body, &mut open_group, open_letter);
                    cur_letter = Some(l);
                    cur_artist = None;
                    letters.push(l);
                    let _ = write!(
                        body,
                        r#"<div class="letter" id="{sid}-{}"><h3>{l}</h3>"#,
                        l as u32
                    );
                    open_letter = true;
                }
                let name = artist_name(e).to_string();
                if cur_artist.as_ref() != Some(&name) {
                    if open_group {
                        body.push_str("</ul></div>");
                    }
                    let _ = write!(body, r#"<div class="g"><h4>{}</h4><ul>"#, esc(&name));
                    open_group = true;
                    cur_artist = Some(name);
                }
                line(&mut body, e, &e.title);
            }
        } else {
            let mut cur_letter = None;
            for e in by_title(entries) {
                let l = letter(&e.sort_title);
                if cur_letter != Some(l) {
                    close(&mut body, &mut open_group, open_letter);
                    cur_letter = Some(l);
                    letters.push(l);
                    let _ = write!(
                        body,
                        r#"<div class="letter" id="{sid}-{}"><h3>{l}</h3><div class="g"><ul>"#,
                        l as u32
                    );
                    open_letter = true;
                    open_group = true;
                }
                let text = if e.artist.is_empty() {
                    e.title.clone()
                } else {
                    format!("{} – {}", e.title, e.artist)
                };
                line(&mut body, e, &text);
            }
        }
        close(&mut body, &mut open_group, open_letter);
        let _ = write!(nav, r#"<div class="nav"><span>{name}:</span>"#);
        for l in letters {
            let _ = write!(nav, r##"<a href="#{sid}-{}">{l}</a>"##, l as u32);
        }
        nav.push_str("</div>");
    }
    let slips = if prefs.slips {
        let one = r#"<div class="slip"><strong>Song request</strong><p>Your name</p><p>Song number</p><p>Artist</p><p>Title</p></div>"#;
        format!(r#"<section class="slips">{}</section>"#, one.repeat(8))
    } else {
        String::new()
    };
    let how = if prefs.slips {
        format!("<p class=\"how\">{}</p>", esc(HOW_TO))
    } else {
        String::new()
    };
    format!(
        r#"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{t}</title>
<style>
body{{font-family:system-ui,-apple-system,"Segoe UI",Roboto,"DejaVu Sans",sans-serif;margin:0;color:#111;background:#fff}}
header{{position:sticky;top:0;background:#fff;padding:12px 16px 8px;border-bottom:1px solid #ccc;z-index:1}}
h1{{margin:0 0 2px;font-size:1.5em}} .count,.how{{margin:2px 0;color:#555}}
#q{{width:100%;box-sizing:border-box;font-size:1.2em;padding:8px 10px;margin:8px 0 6px;border:1px solid #999;border-radius:6px}}
.nav{{display:flex;flex-wrap:wrap;gap:2px 4px;align-items:center;font-size:.95em}} .nav span{{color:#555;margin-right:4px}}
.nav a{{padding:2px 6px;text-decoration:none;color:#1a4fa0;border-radius:4px}} .nav a:hover{{background:#e8eefa}}
main{{padding:0 16px 40px;max-width:46em}}
h2.sec{{column-span:all;margin:18px 0 4px;font-size:1.2em;color:#444}}
h3{{font-size:1.3em;border-bottom:2px solid #111;margin:14px 0 4px;break-after:avoid}}
h4{{margin:8px 0 1px;font-size:1em;break-after:avoid}}
.g{{break-inside:avoid-column}} ul{{list-style:none;margin:0;padding:0}}
li{{padding:1px 0;display:flex;gap:8px;align-items:baseline}} li b{{min-width:3.6em;text-align:right;color:#333}}
li .t{{flex:1}} .d{{color:#888;font-size:.8em;white-space:nowrap}}
.hide{{display:none!important}} #none{{display:none;padding:16px;color:#555}}
.slips{{display:grid;grid-template-columns:1fr 1fr;gap:0;break-before:page}}
.slip{{border:1px dashed #999;padding:12px 18px;height:2.4in;box-sizing:border-box;break-inside:avoid}} .slip p{{border-bottom:1px solid #666;padding-top:18px;margin:0 0 4px;color:#444}}
@media screen{{.slips{{display:none}}}}
@media print{{header{{position:static;border:0}} #q,.nav{{display:none}} main{{columns:2;column-gap:28px;max-width:none;font-size:9pt}}}}
</style></head><body>
<header><h1>{t}</h1><p class="count">{count}</p>{how}
<input id="q" type="search" placeholder="Search artist, title or song number" autocomplete="off">
{nav}</header>
<main id="m">{body}</main><p id="none">No songs match.</p>
{slips}
<script>
const q=document.getElementById('q'),m=document.getElementById('m'),none=document.getElementById('none');
const items=[...m.querySelectorAll('li')];
q.addEventListener('input',()=>{{
  const words=q.value.toLowerCase().split(/\s+/).filter(Boolean);
  let shown=0;
  for(const li of items){{const ok=words.every(w=>li.dataset.s.includes(w));li.classList.toggle('hide',!ok);if(ok)shown++;}}
  for(const g of m.querySelectorAll('.g,.letter')){{g.classList.toggle('hide',!g.querySelector('li:not(.hide)'));}}
  for(const h of m.querySelectorAll('h2.sec')){{h.classList.toggle('hide',words.length>0&&shown===0);}}
  none.style.display=shown?'none':'block';
}});
</script></body></html>
"#,
        t = esc(&title),
        count = songs_count(entries.len()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(number: u32, artist: &str, title: &str, disc: Option<&str>) -> Entry {
        Entry {
            number,
            artist: artist.into(),
            title: title.into(),
            disc_id: disc.map(Into::into),
            sort_artist: sort_key(&crate::host::search::normalize(artist)),
            sort_title: sort_key(&crate::host::search::normalize(title)),
        }
    }

    fn sample() -> Vec<Entry> {
        vec![
            e(3, "The Beatles", "Yesterday", Some("SC8001-05")),
            e(1, "ABBA", "Waterloo", None),
            e(7, "Beyoncé", "Halo", None),
            e(2, "ABBA", "Dancing Queen", None),
            e(9, "", "Happy Birthday", None),
            e(4, "50 Cent", "In Da Club", None),
        ]
    }

    #[test]
    fn file_names_from_titles() {
        assert_eq!(
            file_stem("Friday Karaoke @ The Anchor!"),
            "Friday Karaoke The Anchor"
        );
        assert_eq!(file_stem("../../etc"), "etc");
        assert_eq!(file_stem("  "), "Songbook");
    }

    #[test]
    fn artists_in_book_order() {
        let s = sample();
        let order: Vec<u32> = by_artist(&s).iter().map(|e| e.number).collect();
        // # first, "The" ignored, accents folded, no artist last.
        assert_eq!(order, [4, 2, 1, 3, 7, 9]);
        let titles: Vec<u32> = by_title(&s).iter().map(|e| e.number).collect();
        assert_eq!(titles, [2, 7, 9, 4, 1, 3]);
        assert_eq!(songs_count(15959), "15,959 songs");
        assert_eq!(songs_count(1), "1 song");
    }

    #[test]
    fn web_page_is_escaped_and_searchable() {
        let mut s = sample();
        s.push(e(10, "<script>", "Tom & Jerry's \"Song\"", None));
        let page = html(&s, &SongbookPrefs::default());
        assert!(!page.contains("<script>\""), "{page}");
        assert!(page.contains("&lt;script&gt;"));
        assert!(page.contains("Tom &amp; Jerry&#39;s &quot;Song&quot;"));
        assert!(page.contains(r#"data-s="3 the beatles yesterday sc8001-05""#));
        assert!(page.contains("SC8001-05"));
        assert_eq!(page.matches(r#"class="slip""#).count(), 8);
        let no_disc = html(
            &s,
            &SongbookPrefs {
                disc_ids: false,
                slips: false,
                ..Default::default()
            },
        );
        assert!(!no_disc.contains(r#"class="d""#));
        assert!(!no_disc.contains(r#"class="slip""#));
    }

    #[test]
    fn every_song_makes_it_into_the_pdf() {
        // Big enough for many pages and columns, with long names.
        let mut s = Vec::new();
        for i in 0..3000u32 {
            let artist = format!("Artist {}", i / 7);
            let title = format!("A Rather Long Song Title Number {i} (Extended Karaoke Version)");
            s.push(e(
                i + 1,
                &artist,
                &title,
                (i % 3 == 0).then_some("SC8001-05"),
            ));
        }
        for order in [Order::Artist, Order::Title, Order::Both] {
            let prefs = SongbookPrefs {
                order,
                paper: Paper::A4,
                ..Default::default()
            };
            let pdf = pdf(&s, &prefs);
            let text = String::from_utf8_lossy(&pdf);
            assert!(text.starts_with("%PDF-1.4"));
            assert!(text.trim_end().ends_with("%%EOF"));
            let pages: usize = text
                .split("/Type /Pages /Kids [")
                .nth(1)
                .unwrap()
                .split(']')
                .next()
                .unwrap()
                .matches(" 0 R")
                .count();
            // ~110 songs a page, plus the slips page.
            let per_book = if order == Order::Both { 2 } else { 1 };
            assert!(
                pages >= per_book * 3000 / 130 && pages <= per_book * 3000 / 80 + 3,
                "{order:?}: {pages} pages"
            );
        }
    }
}
