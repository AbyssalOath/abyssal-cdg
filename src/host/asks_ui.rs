//! The 📝 Requests window: songs guests asked for that aren't in the
//! library (see `asks.rs`), to work through after the night.

use super::asks::{self, AskBook};
use egui::RichText;

#[derive(Default)]
pub struct RequestsWindow {
    pub open: bool,
    /// The last export's result, shown under the buttons.
    note: Option<String>,
}

impl RequestsWindow {
    /// The top bar's button, with how many requests aren't done yet.
    pub fn button(&mut self, ui: &mut egui::Ui, book: &AskBook) {
        let open = book.open_count();
        let text = if open > 0 {
            format!("📝 Requests ({open})")
        } else {
            "📝 Requests".to_string()
        };
        if ui
            .button(text)
            .on_hover_text("Songs guests asked for that aren't in your library.")
            .clicked()
        {
            self.open = !self.open;
        }
    }

    pub fn ui(&mut self, ctx: &egui::Context, book: &mut AskBook, asks_on: bool) {
        if !self.open {
            return;
        }
        let mut open = true;
        egui::Window::new("📝 Song requests")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([560.0, 420.0])
            .show(ctx, |ui| self.contents(ui, book, asks_on));
        self.open &= open;
        book.save_if_changed();
    }

    fn contents(&mut self, ui: &mut egui::Ui, book: &mut AskBook, asks_on: bool) {
        ui.label(
            RichText::new(
                "Songs guests asked for from their phones that aren't in your library. Tick \
                 them off as you get them.",
            )
            .small()
            .weak(),
        );
        if !asks_on {
            ui.label(
                RichText::new(
                    "Guests can't ask right now (⚙ Host settings → 📱 Phones → Songs you don't \
                     have).",
                )
                .small()
                .color(egui::Color32::from_rgb(230, 160, 60)),
            );
        }
        if let Some(e) = &book.save_error {
            ui.colored_label(egui::Color32::from_rgb(230, 160, 60), e);
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    book.len() > 0,
                    egui::Button::new("💾 Export for a spreadsheet…"),
                )
                .clicked()
            {
                self.export(book);
            }
            let done = book.len() - book.open_count();
            if ui
                .add_enabled(
                    done > 0,
                    egui::Button::new(format!("🗑 Delete done ({done})")),
                )
                .clicked()
            {
                book.remove_done();
            }
        });
        if let Some(n) = &self.note {
            ui.label(RichText::new(n).small());
        }
        ui.separator();
        if book.len() == 0 {
            ui.label(RichText::new("No requests yet.").weak());
            return;
        }
        let mut toggle = None;
        let mut delete = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("asks")
                    .num_columns(5)
                    .striped(true)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        ui.strong("Got it");
                        ui.strong("Song");
                        ui.strong("From");
                        ui.strong("When");
                        ui.label("");
                        ui.end_row();
                        for a in book.list() {
                            let mut done = a.done;
                            if ui.checkbox(&mut done, "").changed() {
                                toggle = Some((a.id, done));
                            }
                            ui.vertical(|ui| {
                                ui.set_min_width(240.0);
                                let song = match (a.artist.is_empty(), a.title.is_empty()) {
                                    (false, false) => format!("{} - {}", a.artist, a.title),
                                    (true, _) => a.title.clone(),
                                    (_, true) => a.artist.clone(),
                                };
                                let mut t = RichText::new(song);
                                if a.done {
                                    t = t.weak().strikethrough();
                                }
                                ui.label(t);
                                if !a.note.is_empty() {
                                    ui.label(RichText::new(&a.note).small().weak());
                                }
                                if let Some(n) = a.found {
                                    ui.label(
                                        RichText::new(format!("🎉 In the library now as #{n}"))
                                            .small()
                                            .color(egui::Color32::from_rgb(99, 210, 143)),
                                    );
                                }
                            });
                            ui.add_sized(
                                [90.0, 18.0],
                                egui::Label::new(a.from.as_deref().unwrap_or("-")).truncate(),
                            );
                            ui.label(RichText::new(asks::when(a.at)).small());
                            if ui.small_button("🗑").on_hover_text("Delete").clicked() {
                                delete = Some(a.id);
                            }
                            ui.end_row();
                        }
                    });
            });
        if let Some((id, done)) = toggle {
            book.set_done(id, done);
        }
        if let Some(id) = delete {
            book.remove(id);
        }
    }

    fn export(&mut self, book: &AskBook) {
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("song requests.csv")
            .add_filter("CSV (spreadsheet)", &["csv"])
            .save_file()
        else {
            return;
        };
        self.note = Some(match std::fs::write(&path, book.csv()) {
            Ok(()) => format!("Saved {}.", path.display()),
            Err(e) => format!("Couldn't save it: {e}"),
        });
    }
}
