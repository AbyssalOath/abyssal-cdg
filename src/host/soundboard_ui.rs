//! The 🔊 Sound board window: big pads to press, a volume each and one for
//! the board, and changing the pads (see `soundboard.rs`).

use super::night::Night;
use super::soundboard::{self, PadSound, KEYS, MAX_NAME_CHARS, MAX_PADS, MAX_VOLUME_PCT};
use egui::{Color32, RichText};
use std::time::Duration;

#[derive(Default)]
pub struct BoardWindow {
    pub open: bool,
    /// Changing the pads (names, order, taking off, adding).
    editing: bool,
    error: Option<String>,
}

impl BoardWindow {
    pub fn button(&mut self, ui: &mut egui::Ui) {
        if ui
            .button("🔊 Sound board")
            .on_hover_text(
                "Applause, an air horn, a drum roll and your own sounds, over the song or the \
                 music. F1 to F8 play the first eight.",
            )
            .clicked()
        {
            self.open = !self.open;
        }
    }
}

const COLUMNS: usize = 4;

impl Night {
    pub fn board_window(&mut self, ctx: &egui::Context) {
        if !self.board_win.open {
            return;
        }
        let mut open = true;
        let mut press = None;
        let mut stop = false;
        let mut add_file = false;
        let mut bring_back = None;
        let mut remove = None;
        let mut shift = None;
        let playing = self.player.pads_playing();
        egui::Window::new("🔊 Sound board")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(560.0)
            .show(ctx, |ui| {
                let editing = self.board_win.editing;
                let b = &mut self.board;
                ui.horizontal(|ui| {
                    ui.label("Board volume");
                    ui.add(egui::Slider::new(&mut b.volume_pct, 0..=MAX_VOLUME_PCT).suffix("%"))
                        .on_hover_text("All the pads, under the main volume.");
                    ui.separator();
                    if ui
                        .add_enabled(!playing.is_empty(), egui::Button::new("⏹ Stop all"))
                        .clicked()
                    {
                        stop = true;
                    }
                    let label = if editing { "✔ Done" } else { "✏ Change the pads" };
                    if ui.button(label).clicked() {
                        self.board_win.editing = !editing;
                    }
                });
                ui.add_space(6.0);
                egui::Grid::new("board_pads")
                    .num_columns(COLUMNS)
                    .spacing([8.0, 10.0])
                    .show(ui, |ui| {
                        let n = b.pads.len();
                        for (i, pad) in b.pads.iter_mut().enumerate() {
                            ui.vertical(|ui| {
                                ui.set_width(126.0);
                                let on = playing.contains(&pad.id);
                                let key = (i < KEYS).then(|| format!("F{}", i + 1));
                                let mut text = RichText::new(&pad.name).strong();
                                if on {
                                    text = text.color(Color32::BLACK);
                                }
                                let mut button = egui::Button::new(text).min_size(egui::vec2(126.0, 52.0));
                                if on {
                                    button = button.fill(Color32::from_rgb(120, 200, 255));
                                }
                                let r = ui.add_enabled(!editing, button);
                                let r = match &key {
                                    Some(k) => r.on_hover_text(format!("Or press {k}.")),
                                    None => r,
                                };
                                if r.clicked() {
                                    press = Some(pad.id);
                                }
                                if editing {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut pad.name)
                                            .char_limit(MAX_NAME_CHARS)
                                            .desired_width(126.0),
                                    );
                                    ui.horizontal(|ui| {
                                        if ui.add_enabled(i > 0, egui::Button::new("◀").small()).on_hover_text("Earlier").clicked() {
                                            shift = Some((pad.id, true));
                                        }
                                        if ui.add_enabled(i + 1 < n, egui::Button::new("▶").small()).on_hover_text("Later").clicked() {
                                            shift = Some((pad.id, false));
                                        }
                                        if ui.small_button("🗑").on_hover_text("Take it off the board").clicked() {
                                            remove = Some(pad.id);
                                        }
                                    });
                                } else {
                                    ui.horizontal(|ui| {
                                        if let Some(k) = &key {
                                            ui.label(RichText::new(k).weak().small());
                                        }
                                        ui.spacing_mut().slider_width = 80.0;
                                        ui.add(
                                            egui::Slider::new(&mut pad.volume_pct, 0..=MAX_VOLUME_PCT)
                                                .show_value(false),
                                        )
                                        .on_hover_text(format!("This pad's volume: {}%", pad.volume_pct));
                                    });
                                }
                            });
                            if (i + 1) % COLUMNS == 0 {
                                ui.end_row();
                            }
                        }
                    });
                if b.pads.is_empty() {
                    ui.label(RichText::new("No pads. Click ✏ Change the pads to add some.").weak());
                }
                if editing {
                    ui.add_space(6.0);
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(b.pads.len() < MAX_PADS, egui::Button::new("➕ Add your own sound…"))
                            .on_hover_text(format!(
                                "A sound file (MP3, WAV, OGG, FLAC, M4A...), up to {} MB; the first \
                                 minute plays. A copy is kept, so the file can move.",
                                soundboard::MAX_FILE_BYTES / 1024 / 1024
                            ))
                            .clicked()
                        {
                            add_file = true;
                        }
                        for m in b.missing_builtins() {
                            if ui.button(format!("➕ {}", m.name())).on_hover_text("Bring the built-in sound back").clicked() {
                                bring_back = Some(m);
                            }
                        }
                    });
                    ui.checkbox(&mut b.on_remote, "On the KJ's phone remote too");
                }
                if let Some(e) = &self.board_win.error {
                    ui.colored_label(Color32::from_rgb(230, 120, 90), e);
                }
            });
        if !open {
            self.board_win.open = false;
            self.board_win.editing = false;
        }
        if let Some(id) = press {
            self.pad_press(id);
        }
        if stop {
            self.player.pads_stop();
        }
        if let Some((id, earlier)) = shift {
            self.board.shift(id, earlier);
        }
        if let Some(id) = remove {
            // (Its copy goes when the settings are saved: `soundboard::tidy`.)
            self.board.remove(id);
        }
        if let Some(b) = bring_back {
            self.board.add(b.name(), PadSound::Builtin { sound: b });
        }
        if add_file {
            self.add_own_sound();
        }
        if !playing.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn add_own_sound(&mut self) {
        let Some(from) = rfd::FileDialog::new()
            .add_filter(
                "Sounds",
                &[
                    "mp3", "wav", "ogg", "flac", "m4a", "aac", "opus", "aiff", "aif",
                ],
            )
            .pick_file()
        else {
            return;
        };
        let Some(dir) = self.data_dir().map(std::path::Path::to_path_buf) else {
            self.board_win.error =
                Some("There's no folder to keep sounds in on this computer.".into());
            return;
        };
        match soundboard::import(&dir, &from) {
            Ok(file) => {
                let name = soundboard::name_from_file(&from);
                self.board.add(&name, PadSound::File { file });
                self.board_win.error = None;
            }
            Err(e) => self.board_win.error = Some(e),
        }
    }
}
