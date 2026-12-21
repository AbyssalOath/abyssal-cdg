//! The singer's name box with known names under it, and the "Known
//! singers" window.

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
