//! The singer's name box with known names under it, and the "Known
//! singers" window.

use super::bring_in::{self, Incoming};
use super::keyshift::Adjust;
use super::night::Night;
use super::people::{self, Again, Known, Person};
use super::recap::{count_of, local};
use super::worker::LibraryIndex;
use eframe::egui::{self, RichText};

/// The names under a name box.
#[derive(Default)]
pub struct Suggestions {
    /// Since something was typed, until a name is picked.
    pub open: bool,
    /// The one picked out with the arrow keys.
    at: Option<usize>,
}

/// A box for a singer's name. Known names that fit are listed under it:
/// click one, or ↓ and Enter. Returns the box and whether one was picked.
pub fn name_box(
    ui: &mut egui::Ui,
    id: egui::Id,
    name: &mut String,
    s: &mut Suggestions,
    known: &[Known],
    width: f32,
) -> (egui::Response, bool) {
    let list = if s.open {
        people::suggest(name, known)
    } else {
        Vec::new()
    };
    s.at = s.at.filter(|&i| i < list.len());
    let mut picked = None;
    // Before the box takes the keys itself.
    if !list.is_empty() && ui.memory(|m| m.has_focus(id)) {
        ui.input_mut(|i| {
            let none = egui::Modifiers::NONE;
            if i.consume_key(none, egui::Key::ArrowDown) {
                s.at = Some(s.at.map_or(0, |a| (a + 1).min(list.len() - 1)));
            }
            if i.consume_key(none, egui::Key::ArrowUp) {
                s.at = s.at.and_then(|a| a.checked_sub(1));
            }
            if s.at.is_some() && i.consume_key(none, egui::Key::Enter) {
                picked = s.at;
            }
        });
    }
    let r = ui.add(
        egui::TextEdit::singleline(name)
            .id(id)
            .hint_text("Name")
            .desired_width(width),
    );
    if r.changed() {
        s.open = true;
        s.at = None;
        // The names are looked up from the next frame on.
        ui.ctx().request_repaint();
    }
    for (i, k) in list.iter().enumerate() {
        let mut text = egui::text::LayoutJob::default();
        let font = egui::TextStyle::Small.resolve(ui.style());
        let v = ui.visuals();
        let strong = v.strong_text_color();
        let weak = if s.at == Some(i) {
            strong
        } else {
            v.weak_text_color()
        };
        text.append(&k.name, 0.0, egui::TextFormat::simple(font.clone(), strong));
        text.append(&k.hint, 8.0, egui::TextFormat::simple(font, weak));
        let fill = if s.at == Some(i) {
            v.selection.bg_fill
        } else {
            egui::Color32::TRANSPARENT
        };
        // Not in the Tab order: Tab goes on to the next box.
        let clicked = egui::Frame::new()
            .fill(fill)
            .inner_margin(egui::Margin::symmetric(4, 1))
            .show(ui, |ui| {
                ui.set_max_width(width);
                ui.add(
                    egui::Label::new(text)
                        .selectable(false)
                        .truncate()
                        .sense(egui::Sense::CLICK),
                )
            })
            .inner
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked();
        if clicked {
            picked = Some(i);
        }
    }
    if let Some(k) = picked.and_then(|i| list.get(i)) {
        *name = k.name.clone();
        *s = Suggestions::default();
        ui.ctx().request_repaint();
        return (r, true);
    }
    (r, false)
}

/// "key +2, tempo 90%" (empty: as it is).
pub fn adjust_text(a: Adjust) -> String {
    let key = (a.key != 0).then(|| format!("key {}", a.key_label()));
    let tempo = (a.tempo != 100).then(|| format!("tempo {}%", a.tempo));
    let parts: Vec<String> = [key, tempo].into_iter().flatten().collect();
    parts.join(", ")
}

/// Songs to sing again, one a line. Returns the one clicked.
pub fn again_list<'a>(ui: &mut egui::Ui, songs: &'a [Again]) -> Option<&'a Again> {
    let mut clicked = None;
    for a in songs {
        let mut text = a.label.clone();
        let adjust = adjust_text(a.adjust);
        if !adjust.is_empty() {
            text.push_str(&format!("  · {adjust}"));
        }
        if a.times > 1 {
            text.push_str(&format!("  · {} times", a.times));
        }
        let button = egui::Button::new(RichText::new(text).small())
            .frame_when_inactive(false)
            .truncate();
        if ui
            .add_enabled(a.song.is_some(), button)
            .on_hover_text("Queue it for them, in the key and tempo they last sang it in")
            .on_disabled_hover_text("Not in your library now")
            .clicked()
        {
            clicked = Some(a);
        }
    }
    clicked
}

/// "19 Dec 2026" (empty if it isn't known).
fn day(at: u64) -> String {
    local(at)
        .map(|t| t.format("%-d %b %Y").to_string())
        .unwrap_or_default()
}

#[derive(Default)]
pub struct PeopleWindow {
    open: bool,
    find: String,
    /// Whose "Forget" was pressed, waiting for a yes.
    confirm: Option<String>,
    confirm_all: bool,
    /// Whose songs are listed.
    expanded: Option<String>,
    /// A file of singers read, waiting for "Bring them in".
    incoming: Option<(Incoming, Preview)>,
    /// What happened last (bringing in or exporting), and if it went wrong.
    note: Option<(String, bool)>,
}

/// What bringing in a file would do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preview {
    /// Singers already known here.
    pub known: usize,
    /// Songs in the library now.
    pub in_library: usize,
    /// Past nights not here yet.
    pub new_nights: usize,
}

/// The three ways singers are exported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Export {
    Backup,
    Spreadsheet,
    OpenKj,
}

impl Night {
    /// What bringing `inc` in would do.
    pub fn bring_in_preview(&self, inc: &Incoming, index: &LibraryIndex) -> Preview {
        let names: std::collections::HashSet<String> = self
            .known_people()
            .iter()
            .map(|p| p.name.to_lowercase())
            .collect();
        let finder = people::Finder::new(index);
        let kept: std::collections::HashSet<u64> = self
            .data_dir()
            .map(|d| {
                super::recap::kept(d)
                    .into_iter()
                    .map(|(_, r)| r.start)
                    .collect()
            })
            .unwrap_or_default();
        Preview {
            known: inc
                .people
                .iter()
                .filter(|p| names.contains(&p.name.to_lowercase()))
                .count(),
            in_library: inc
                .people
                .iter()
                .flat_map(|p| people::again(p, &finder, index))
                .filter(|a| a.song.is_some())
                .count(),
            new_nights: inc
                .nights
                .iter()
                .filter(|n| !kept.contains(&n.start))
                .count(),
        }
    }

    /// Brings `inc` in: the singers merged into those known, and a
    /// backup's nights not here yet kept with ours. Says what it did.
    pub fn bring_in(&mut self, inc: Incoming) -> Result<String, String> {
        let mut nights = 0;
        if !inc.nights.is_empty() {
            let dir = self
                .data_dir()
                .ok_or("There's no folder to keep past nights in.")?
                .to_path_buf();
            let kept: std::collections::HashSet<u64> = super::recap::kept(&dir)
                .into_iter()
                .map(|(_, r)| r.start)
                .collect();
            let now = super::night::unix_now();
            for n in inc.nights.iter().filter(|n| !kept.contains(&n.start)) {
                super::recap::keep(&dir, n, now)
                    .map_err(|e| format!("Couldn't keep a past night: {e}"))?;
                nights += 1;
            }
            self.past_nights_changed();
        }
        let (new, known) = self.people.bring_in(inc.people);
        let mut said = vec![format!(
            "Brought in {}",
            super::recap::count_of(new, "new singer")
        )];
        if known > 0 {
            said.push(format!(
                "{} already known got their songs added",
                super::recap::count_of(known, "singer")
            ));
        }
        if nights > 0 {
            said.push(format!(
                "and {}",
                super::recap::count_of(nights, "past night")
            ));
        }
        Ok(format!("{}.", said.join(", ")))
    }

    /// Writes the singers known (and, for a backup, the nights kept) to
    /// `path`.
    pub fn export_singers(&self, kind: Export, path: &std::path::Path) -> std::io::Result<()> {
        let people = self.people.list(&self.recaps());
        let text = match kind {
            Export::Backup => {
                let mut nights: Vec<_> = self
                    .data_dir()
                    .map(|d| super::recap::kept(d).into_iter().map(|(_, r)| r).collect())
                    .unwrap_or_default();
                nights.reverse();
                bring_in::backup(&people, &nights, super::night::unix_now())
            }
            Export::Spreadsheet => bring_in::to_csv(&people),
            Export::OpenKj => bring_in::to_openkj(&people),
        };
        std::fs::write(path, text)
    }
}

impl PeopleWindow {
    pub fn button(&mut self, ui: &mut egui::Ui) {
        if ui
            .button("👥 Known singers")
            .on_hover_text("Everyone who has sung here before, and what's remembered about them.")
            .clicked()
        {
            *self = PeopleWindow {
                open: !self.open,
                ..Default::default()
            };
        }
    }

    pub fn ui(&mut self, ctx: &egui::Context, night: &mut Night, index: &LibraryIndex) {
        if !self.open {
            return;
        }
        let mut open = true;
        egui::Window::new("👥 Known singers")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([460.0, 480.0])
            .show(ctx, |ui| self.contents(ui, night, index));
        self.open &= open;
    }

    fn contents(&mut self, ui: &mut egui::Ui, night: &mut Night, index: &LibraryIndex) {
        let mut on = night.people.is_on();
        if ui
            .checkbox(&mut on, "Remember who sings, from night to night")
            .on_hover_text(
                "Their name, the songs they sang and in which key, so their name comes up when \
                 you type it. Switched off, nobody new is added; who's listed here stays until \
                 you forget them.",
            )
            .changed()
        {
            night.people.set_on(on, &night.recaps());
        }
        ui.label(
            RichText::new(
                "Kept on this computer only. Two people with the same name count as one.",
            )
            .small()
            .weak(),
        );
        self.bring_in_ui(ui, night, index);
        let people = night.known_people();
        if people.is_empty() {
            ui.separator();
            ui.label("Nobody yet. Singers are added once they've sung a song.");
            return;
        }
        ui.horizontal(|ui| {
            ui.label("🔍");
            ui.add(
                egui::TextEdit::singleline(&mut self.find)
                    .hint_text("Find a singer")
                    .desired_width(200.0),
            );
            ui.label(RichText::new(count_of(people.len(), "singer")).weak());
        });
        ui.separator();
        let find = self.find.trim().to_lowercase();
        let shown: Vec<&Person> = people
            .iter()
            .filter(|p| p.name.to_lowercase().contains(&find))
            .collect();
        if shown.is_empty() {
            ui.label(RichText::new("Nobody by that name.").weak());
        }
        let height = (ui.available_height() - 40.0).max(80.0);
        let mut forget = None;
        egui::ScrollArea::vertical()
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for p in shown {
                    ui.horizontal(|ui| self.row(ui, p, &mut forget));
                    if self.expanded.as_ref() != Some(&p.name) {
                        continue;
                    }
                    let songs = night.sang_before(&p.name, index);
                    ui.indent("known_songs", |ui| {
                        if let Some(a) = again_list(ui, &songs) {
                            night.sing_again(&p.name, a);
                        }
                    });
                }
            });
        if let Some(name) = forget {
            night.forget_person(&name);
        }
        ui.separator();
        ui.horizontal(|ui| {
            if !self.confirm_all {
                self.confirm_all = ui.button("Forget everyone…").clicked();
                return;
            }
            ui.label("Forget everyone here for good, regulars' photos and favorites too?");
            if ui.button("Forget everyone").clicked() {
                night.forget_everyone();
                self.confirm_all = false;
            }
            if ui.button("Cancel").clicked() {
                self.confirm_all = false;
            }
        });
    }

    /// Bringing singers in from a file, and exporting them.
    fn bring_in_ui(&mut self, ui: &mut egui::Ui, night: &mut Night, index: &LibraryIndex) {
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        ui.horizontal(|ui| {
            if ui
                .button("📥 Bring in singers…")
                .on_hover_text(
                    "From OpenKJ (in OpenKJ: Regular singers, Export), a spreadsheet (CSV: singer, \
                     artist, title, and a key if you like), or a backup made here. You see what \
                     it brings before anything changes.",
                )
                .clicked()
            {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Singers", &["json", "xml", "csv", "txt"])
                    .pick_file()
                {
                    match bring_in::read(&path) {
                        Ok(inc) => {
                            let preview = night.bring_in_preview(&inc, index);
                            self.incoming = Some((inc, preview));
                            self.note = None;
                        }
                        Err(e) => self.note = Some((e, true)),
                    }
                }
            }
            ui.menu_button("📤 Export…", |ui| {
                let choices = [
                    (
                        Export::Backup,
                        "A backup (singers and past nights)",
                        format!("Abyssal backup {today}.json"),
                        "json",
                    ),
                    (
                        Export::Spreadsheet,
                        "A spreadsheet (CSV)",
                        format!("Abyssal singers {today}.csv"),
                        "csv",
                    ),
                    (
                        Export::OpenKj,
                        "For OpenKJ",
                        format!("Abyssal singers for OpenKJ {today}.json"),
                        "json",
                    ),
                ];
                for (kind, label, name, ext) in choices {
                    if ui.button(label).clicked() {
                        ui.close();
                        if let Some(path) = rfd::FileDialog::new()
                            .set_file_name(&name)
                            .add_filter(ext, &[ext])
                            .save_file()
                        {
                            self.note = Some(match night.export_singers(kind, &path) {
                                Ok(()) => (format!("Saved {}.", path.display()), false),
                                Err(e) => (format!("Couldn't save it: {e}"), true),
                            });
                        }
                    }
                }
            });
        });
        if let Some((text, bad)) = &self.note {
            let color = if *bad {
                egui::Color32::from_rgb(230, 120, 90)
            } else {
                ui.visuals().weak_text_color()
            };
            ui.label(RichText::new(text).small().color(color));
        }
        let Some((inc, preview)) = &self.incoming else {
            return;
        };
        let mut done = None;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.strong(format!(
                "From {}: {}, {}.",
                inc.from,
                count_of(inc.people.len(), "singer"),
                count_of(inc.songs(), "song")
            ));
            if preview.known > 0 {
                let (n, are) = match preview.known {
                    1 => ("1 of them".to_string(), "is"),
                    n => (format!("{n} of them"), "are"),
                };
                ui.label(format!(
                    "{n} {are} known here already: their songs are added to what's known about them."
                ));
            }
            if inc.songs() > 0 {
                ui.label(format!(
                    "{} of the songs are in your library now; the rest can be sung again once they are.",
                    preview.in_library
                ));
            }
            if preview.new_nights > 0 {
                ui.label(format!("And {}, for 📊 Recap and Popular here.", count_of(preview.new_nights, "past night")));
            }
            if !night.people.is_on() {
                ui.label(
                    RichText::new("Remembering singers is off: they're kept, but their names come up only when it's on.")
                        .small()
                        .weak(),
                );
            }
            ui.horizontal(|ui| {
                if ui.button("Bring them in").clicked() {
                    done = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    done = Some(false);
                }
            });
        });
        match done {
            Some(true) => {
                let (inc, _) = self.incoming.take().expect("shown");
                self.note = Some(match night.bring_in(inc) {
                    Ok(said) => (said, false),
                    Err(e) => (e, true),
                });
            }
            Some(false) => self.incoming = None,
            None => {}
        }
    }

    fn row(&mut self, ui: &mut egui::Ui, p: &Person, forget: &mut Option<String>) {
        let open = self.expanded.as_ref() == Some(&p.name);
        let arrow = match (p.songs.is_empty(), open) {
            (true, _) => "",
            (_, true) => "⏷ ",
            (_, false) => "⏵ ",
        };
        let name = RichText::new(format!("{arrow}{}", p.name)).strong();
        let r = ui.add(
            egui::Label::new(name)
                .selectable(false)
                .sense(egui::Sense::click()),
        );
        if !p.songs.is_empty() && r.on_hover_text("Their songs, to sing again").clicked() {
            self.expanded = (!open).then(|| p.name.clone());
        }
        if self.confirm.as_ref() == Some(&p.name) {
            ui.label("Forget for good?");
            if ui.small_button("Forget").clicked() {
                *forget = Some(p.name.clone());
                self.confirm = None;
            }
            if ui.small_button("Cancel").clicked() {
                self.confirm = None;
            }
            return;
        }
        ui.label(RichText::new(about(p)).small().weak());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .small_button("Forget…")
                .on_hover_text(
                    "Forgets their songs and keys, and their photo and favorites if they're a \
                     regular. Recaps of past nights still name them: delete those in 📊 Recap.",
                )
                .clicked()
            {
                self.confirm = Some(p.name.clone());
            }
        });
    }
}

/// "3 nights · 7 songs · last here 19 Dec 2026"
pub fn about(p: &Person) -> String {
    if p.nights == 0 {
        if let Some(from) = &p.from {
            let mut parts = vec![format!("from {from}"), count_of(p.songs.len(), "song")];
            let day = day(p.last);
            if !day.is_empty() {
                parts.push(format!("last sang {day}"));
            }
            return parts.join(" · ");
        }
        // A regular who hasn't sung.
        return "kept as a regular".into();
    }
    let mut parts = vec![
        count_of(p.nights as usize, "night"),
        count_of(p.songs.len(), "song"),
    ];
    let day = day(p.last);
    if !day.is_empty() {
        parts.push(format!("last here {day}"));
    }
    parts.join(" · ")
}
