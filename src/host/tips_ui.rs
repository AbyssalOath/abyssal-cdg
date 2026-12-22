//! The 💵 Tips window: noting tips as they come in, and what each night
//! and venue brought (see `tips.rs`).

use super::night::Night;
use super::tips::{money, night_of, parse_amount, MAX_NOTE_CHARS};
use egui::{Color32, RichText};

#[derive(Default)]
pub struct TipsWindow {
    pub open: bool,
    amount: String,
    note: String,
    error: Option<String>,
    /// The night opened to show its tips (night, venue).
    expanded: Option<(String, String)>,
    /// A tip whose 🗑 was pressed, waiting for a yes.
    confirm: Option<usize>,
}

impl TipsWindow {
    pub fn button(&mut self, ui: &mut egui::Ui) {
        if ui
            .button("💵 Tips")
            .on_hover_text(
                "Your own note of tips: what each night and venue brought. Only on this computer.",
            )
            .clicked()
        {
            self.open = !self.open;
        }
    }
}

/// "Sat 19 Dec 2026" for "2026-12-19".
fn day(night: &str) -> String {
    chrono::NaiveDate::parse_from_str(night, "%Y-%m-%d")
        .map(|d| d.format("%a %-d %b %Y").to_string())
        .unwrap_or_else(|_| night.to_string())
}

impl Night {
    pub fn tips_window(&mut self, ctx: &egui::Context, venue: &str) {
        if !self.tips_win.open {
            return;
        }
        let mut open = true;
        let mut changed = false;
        let now = super::night::unix_now();
        egui::Window::new("💵 Tips")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([420.0, 440.0])
            .show(ctx, |ui| {
                let w = &mut self.tips_win;
                let log = &mut self.tips;
                let tonight = night_of(now);
                let nights = log.nights();
                let so_far = nights
                    .iter()
                    .find(|n| n.night == tonight && n.venue == venue)
                    .map_or(0, |n| n.cents);
                ui.label(RichText::new(format!("Tonight at {venue}: {}", money(&log.currency, so_far))).strong());
                ui.horizontal(|ui| {
                    ui.label(&log.currency);
                    let a = ui.add(
                        egui::TextEdit::singleline(&mut w.amount)
                            .hint_text("Amount")
                            .desired_width(70.0),
                    );
                    let n = ui.add(
                        egui::TextEdit::singleline(&mut w.note)
                            .hint_text("Where from (tip jar, an app...)")
                            .char_limit(MAX_NOTE_CHARS)
                            .desired_width(180.0),
                    );
                    let enter = (a.lost_focus() || n.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.button("➕ Add").clicked() || enter {
                        match parse_amount(&w.amount) {
                            Some(cents) => {
                                log.add(now, venue, cents, &w.note);
                                w.amount.clear();
                                w.note.clear();
                                w.error = None;
                                changed = true;
                            }
                            None => w.error = Some("That isn't an amount (like 20 or 12.50).".into()),
                        }
                    }
                });
                if let Some(e) = &w.error {
                    ui.colored_label(Color32::from_rgb(230, 120, 90), e);
                }
                ui.label(
                    RichText::new("Your own note: it stays on this computer, and no money goes through the app.")
                        .small()
                        .weak(),
                );
                ui.separator();
                if nights.is_empty() {
                    ui.label(RichText::new("No tips noted yet.").weak());
                    return;
                }
                let mut remove = None;
                egui::ScrollArea::vertical()
                    .max_height((ui.available_height() - 90.0).max(100.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for n in &nights {
                            let key = (n.night.clone(), n.venue.clone());
                            let is_open = w.expanded.as_ref() == Some(&key);
                            let arrow = if is_open { "⏷" } else { "⏵" };
                            let text = format!(
                                "{arrow} {} · {} · {}  ({})",
                                day(&n.night),
                                n.venue,
                                money(&log.currency, n.cents),
                                n.tips.len()
                            );
                            let r = ui.add(egui::Label::new(text).selectable(false).sense(egui::Sense::click()));
                            if r.clicked() {
                                w.expanded = (!is_open).then_some(key);
                            }
                            if !is_open {
                                continue;
                            }
                            ui.indent("tips_of_night", |ui| {
                                for &i in &n.tips {
                                    let t = &log.tips[i];
                                    ui.horizontal(|ui| {
                                        let time = super::recap::local(t.at)
                                            .map(|x| x.format("%H:%M").to_string())
                                            .unwrap_or_default();
                                        ui.label(RichText::new(time).weak().small());
                                        ui.label(money(&log.currency, t.cents));
                                        ui.label(RichText::new(&t.note).weak());
                                        if w.confirm == Some(i) {
                                            if ui.small_button("Delete").clicked() {
                                                remove = Some(i);
                                            }
                                            if ui.small_button("Keep").clicked() {
                                                w.confirm = None;
                                            }
                                        } else if ui.small_button("🗑").on_hover_text("Delete this one").clicked() {
                                            w.confirm = Some(i);
                                        }
                                    });
                                }
                            });
                        }
                    });
                if let Some(i) = remove {
                    log.remove(i);
                    w.confirm = None;
                    changed = true;
                }
                ui.separator();
                let venues = log.by_venue();
                if venues.len() > 1 {
                    for (v, cents, nights) in &venues {
                        ui.label(format!(
                            "{v}: {} over {}",
                            money(&log.currency, *cents),
                            super::recap::count_of(*nights, "night")
                        ));
                    }
                }
                let total: i64 = venues.iter().map(|v| v.1).sum();
                ui.label(RichText::new(format!("All together: {}", money(&log.currency, total))).strong());
                ui.horizontal(|ui| {
                    ui.label("Money sign");
                    if ui
                        .add(egui::TextEdit::singleline(&mut log.currency).char_limit(4).desired_width(36.0))
                        .changed()
                    {
                        changed = true;
                    }
                    if ui.button("📤 Export (CSV)…").clicked() {
                        let name = format!("Abyssal tips {}.csv", chrono::Local::now().format("%Y-%m-%d"));
                        if let Some(path) = rfd::FileDialog::new().set_file_name(&name).add_filter("csv", &["csv"]).save_file() {
                            w.error = std::fs::write(&path, log.to_csv()).err().map(|e| format!("Couldn't save it: {e}"));
                        }
                    }
                });
            });
        if !open {
            self.tips_win.open = false;
        }
        if changed {
            let saved = self.data_dir().map(|d| self.tips.save(d));
            if let Some(Err(e)) = saved {
                self.tips_win.error = Some(format!("Couldn't save the tips: {e}"));
            }
        }
    }
}
