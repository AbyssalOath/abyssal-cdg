//! The venue bar at the top of Host settings: which venue's settings are
//! in use, and making, renaming and removing venues (`settings::Venue`).

use super::settings::HostSettings;
use egui::RichText;

/// What the host asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VenueAction {
    Switch(usize),
    Add(String),
    Rename(usize, String),
    Remove(usize),
}

#[derive(Default)]
enum Editing {
    #[default]
    None,
    New(String),
    Rename(String),
    Remove,
}

#[derive(Default)]
pub struct VenueBar {
    editing: Editing,
    /// The name box was just shown: type straight into it.
    focus: bool,
}

impl VenueBar {
    /// `room_open`: guests' phones are connected now (a relay change waits
    /// for the next time the room opens).
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        settings: &HostSettings,
        room_open: bool,
    ) -> Option<VenueAction> {
        let mut action = None;
        let current = settings.venue;
        let name = settings.venue_name().to_string();
        ui.horizontal(|ui| {
            ui.strong("🏠 Venue");
            egui::ComboBox::from_id_salt("venue")
                .selected_text(if name.is_empty() { "(no name)" } else { &name })
                .show_ui(ui, |ui| {
                    for (i, v) in settings.venues.iter().enumerate() {
                        let label = if v.name.is_empty() {
                            "(no name)"
                        } else {
                            &v.name
                        };
                        if ui.selectable_label(i == current, label).clicked() && i != current {
                            action = Some(VenueAction::Switch(i));
                            self.editing = Editing::None;
                        }
                    }
                });
            if ui
                .button("➕ New venue…")
                .on_hover_text("Another place you run nights, with its own settings.")
                .clicked()
            {
                self.editing = Editing::New(String::new());
                self.focus = true;
            }
            if ui.button("✏ Rename").clicked() {
                self.editing = Editing::Rename(name.clone());
                self.focus = true;
            }
            if ui
                .add_enabled(settings.venues.len() > 1, egui::Button::new("🗑 Remove"))
                .clicked()
            {
                self.editing = Editing::Remove;
            }
        });
        match &mut self.editing {
            Editing::None => {}
            Editing::New(text) => {
                let mut done = false;
                ui.horizontal(|ui| {
                    ui.label("Its name:");
                    let edit = ui.add(
                        egui::TextEdit::singleline(text)
                            .hint_text("e.g. The Crown")
                            .desired_width(180.0),
                    );
                    if std::mem::take(&mut self.focus) {
                        edit.request_focus();
                    }
                    let ok = !text.trim().is_empty();
                    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.add_enabled(ok, egui::Button::new("Make it")).clicked() || (ok && enter) {
                        action = Some(VenueAction::Add(text.trim().to_string()));
                        done = true;
                    }
                    if ui.button("Cancel").clicked() {
                        done = true;
                    }
                });
                ui.label(
                    RichText::new(format!(
                        "It starts with the same settings as {}: then change what's different.",
                        display(&name)
                    ))
                    .weak(),
                );
                if done {
                    self.editing = Editing::None;
                }
            }
            Editing::Rename(text) => {
                let mut done = false;
                ui.horizontal(|ui| {
                    ui.label("New name:");
                    let edit = ui.add(egui::TextEdit::singleline(text).desired_width(180.0));
                    if std::mem::take(&mut self.focus) {
                        edit.request_focus();
                    }
                    let ok = !text.trim().is_empty();
                    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.add_enabled(ok, egui::Button::new("Save")).clicked() || (ok && enter) {
                        action = Some(VenueAction::Rename(current, text.trim().to_string()));
                        done = true;
                    }
                    if ui.button("Cancel").clicked() {
                        done = true;
                    }
                });
                if done {
                    self.editing = Editing::None;
                }
            }
            Editing::Remove => {
                ui.horizontal(|ui| {
                    ui.label(format!("Remove {} and its settings?", display(&name)));
                    if ui.button("Yes, remove it").clicked() {
                        action = Some(VenueAction::Remove(current));
                        self.editing = Editing::None;
                    }
                    if ui.button("No").clicked() {
                        self.editing = Editing::None;
                    }
                });
            }
        }
        let mut help = String::from(
            "Each venue has its own Playback, Singer screen, Audience screen, Background \
             music, Phones and Recording settings. Karaoke folders, the songbook and singers are the same everywhere.",
        );
        if room_open {
            help.push_str(" Phones stay connected when you switch; a different relay is used the next time you open the room.");
        }
        ui.label(RichText::new(help).weak());
        action
    }
}

fn display(name: &str) -> String {
    if name.is_empty() {
        "this venue".into()
    } else {
        format!("\"{name}\"")
    }
}
