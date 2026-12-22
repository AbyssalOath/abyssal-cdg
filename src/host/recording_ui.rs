//! Recording's settings tab (⏺ Recording) and its part of the transport
//! bar (see `recorder.rs`).

use super::night::Night;
use super::recorder;
use egui::{Color32, RichText};
use std::path::Path;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct RecordingUi {
    /// The computer's sound inputs (looked up when the tab is first shown,
    /// and on ↻: it's slow on some computers).
    inputs: Option<Vec<String>>,
    /// The level shown, falling back slowly.
    level: f32,
    /// Since when nothing's been heard.
    quiet_since: Option<Instant>,
}

const RED: Color32 = Color32::from_rgb(235, 80, 80);

/// Opens a file or folder in the app the system uses for it.
fn open(path: &Path) {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(program).arg(path).spawn();
}

impl Night {
    pub fn recording_settings(&mut self, ui: &mut egui::Ui) {
        let p = &mut self.prefs.record;
        ui.checkbox(&mut p.on, "⏺ Record each song");
        ui.label(
            RichText::new(
                "Off unless you turn it on. Each singer's song is saved as its own file, from \
                 when it starts to when it ends (paused parts left out). Let your singers know: \
                 the singer screen can say ● Recording, and in some places recording people \
                 needs their OK.",
            )
            .small()
            .weak(),
        );
        if !p.on {
            return;
        }
        ui.add_space(8.0);
        ui.strong("What it records");
        ui.label(
            RichText::new(
                "Whatever the sound input below hears. With a mixer: connect its record out, aux \
                 out or USB out to this computer (the line in, or a USB sound card), and pick \
                 that input. You get the singing and the music as the room hears them. With no \
                 mixer: the computer's own microphone records the room.",
            )
            .small()
            .weak(),
        );
        let inputs = self
            .rec_ui
            .inputs
            .get_or_insert_with(recorder::input_devices)
            .clone();
        ui.horizontal(|ui| {
            ui.label("Sound input");
            let shown = p
                .input
                .clone()
                .unwrap_or_else(|| "The computer's default".into());
            egui::ComboBox::from_id_salt("rec_input")
                .selected_text(shown)
                .width(300.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut p.input, None, "The computer's default");
                    for name in inputs.iter() {
                        ui.selectable_value(&mut p.input, Some(name.clone()), name);
                    }
                });
            if ui
                .button("↻")
                .on_hover_text("Look for sound inputs again")
                .clicked()
            {
                self.rec_ui.inputs = None;
            }
        });
        // How loud it is, for setting the feed's level.
        if self.recorder.is_open() {
            let now = self.recorder.level();
            let ui_state = &mut self.rec_ui;
            ui_state.level = now.max(ui_state.level * 0.85);
            if now > 0.01 {
                ui_state.quiet_since = None;
            } else {
                ui_state.quiet_since.get_or_insert_with(Instant::now);
            }
            let level = ui_state.level;
            let color = if level > 0.97 {
                RED
            } else if level > 0.7 {
                Color32::from_rgb(230, 190, 60)
            } else {
                Color32::from_rgb(90, 190, 110)
            };
            ui.horizontal(|ui| {
                ui.label("Level");
                ui.add(
                    egui::ProgressBar::new(level.sqrt())
                        .desired_width(300.0)
                        .fill(color),
                );
            });
            let quiet = ui_state
                .quiet_since
                .is_some_and(|t| t.elapsed() > Duration::from_secs(3));
            if level > 0.97 {
                ui.colored_label(RED, "Too loud: it may distort. Turn the feed down.");
            } else if quiet {
                ui.label(
                    RichText::new(
                        "Nothing heard yet. Sing, or play something through it. On a Mac, \
                         allow the microphone if asked; on Windows, check Privacy, Microphone \
                         in Settings.",
                    )
                    .small()
                    .weak(),
                );
            }
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        } else if let Some(e) = &self.rec_error {
            ui.colored_label(RED, format!("⚠ {e}"));
        }
        let p = &mut self.prefs.record;
        ui.add_space(6.0);
        let folder = p.folder();
        ui.horizontal_wrapped(|ui| {
            ui.label("Saved in");
            let shown = folder
                .as_ref()
                .map_or("(no folder)".into(), |f| f.display().to_string());
            ui.label(RichText::new(shown).monospace());
        });
        ui.horizontal(|ui| {
            if ui.button("Change…").clicked() {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    p.folder = Some(dir);
                }
            }
            if let Some(f) = &folder {
                if ui.button("📂 Open").clicked() {
                    let _ = std::fs::create_dir_all(f);
                    open(f);
                }
            }
            if p.folder.is_some() && ui.button("Back to the usual folder").clicked() {
                p.folder = None;
            }
        });
        ui.label(
            RichText::new(
                "A folder for each night, and a file for each song: its time, who and what.",
            )
            .small()
            .weak(),
        );
        ui.checkbox(
            &mut p.on_screen,
            "Show ● Recording on the singer screen while a song is recorded",
        );
        if crate::ffmpeg_path::check_available().is_err() {
            ui.label(
                RichText::new("Saved as WAV files (MP3 needs ffmpeg, which this copy of the app doesn't have).")
                    .small()
                    .weak(),
            );
        }
        if let Some(last) = self.rec_last.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.label("Last one:");
                let name = last
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if ui.link(name).on_hover_text("Play it").clicked() {
                    open(&last);
                }
            });
        }
    }

    /// Beside the transport buttons, while recording is on.
    pub(super) fn recording_transport(&mut self, ui: &mut egui::Ui) {
        if !self.prefs.record.on {
            return;
        }
        ui.separator();
        match self.recorder.keeping() {
            Some(true) => {
                let file = self
                    .recorder
                    .take_path()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                ui.label(RichText::new("⏺ Recording").color(RED).strong())
                    .on_hover_text(format!(
                        "This song is being recorded. When it ends, it's saved as \"{file}\"."
                    ));
                if ui
                    .button("Don't keep this one")
                    .on_hover_text("Throws this song's recording away when it ends.")
                    .clicked()
                {
                    self.recorder.set_keep(false);
                }
            }
            Some(false) => {
                ui.label(RichText::new("⏺ Not keeping this one").weak());
                if ui.button("↩ Keep it").clicked() {
                    self.recorder.set_keep(true);
                }
            }
            None if self.recorder.is_open() => {
                ui.label(RichText::new("⏺ Recording on").weak())
                    .on_hover_text(
                        "Each singer's song is recorded. Settings: ⚙ Host settings, ⏺ Recording.",
                    );
            }
            None => {
                ui.colored_label(RED, "⏺ Not recording").on_hover_text(
                    "The sound input couldn't be used: see ⚙ Host settings, ⏺ Recording.",
                );
            }
        }
    }
}
