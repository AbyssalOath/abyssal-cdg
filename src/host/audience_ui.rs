//! The 👥 Audience screen tab of Host settings: turning it on, and its own
//! settings, the same kinds as the singer screen's (see `audience.rs`).

use super::audience::{self, AudienceView, Slot, CODE_SIZE_RANGE};
use super::display;
use super::night::Night;
use egui::RichText;
use std::time::{Duration, Instant};

const MAX_TITLE_CHARS: usize = 60;
const MAX_TEXT_CHARS: usize = 200;

impl Night {
    pub(super) fn audience_settings(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(&mut self.look.audience.on, "Use an audience screen");
        ui.label(
            RichText::new(
                "A second window, for a TV the room watches, besides the singer screen the singer \
                 reads the words from: who's singing and what, who's next and about how long \
                 until they're up, and the codes to sign up. Needs a screen of its own: with just \
                 one TV, leave it off. Each venue keeps its own settings here.",
            )
            .weak(),
        );
        if !self.look.audience.on {
            return;
        }
        ui.add_space(6.0);
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            let open = self.audience_win.open;
            if ui
                .button(if open { "Close it" } else { "👥 Open it" })
                .on_hover_text(
                    "Drag it onto the TV, then make it fullscreen: double-click it (Esc leaves \
                     fullscreen). It opens there next time.",
                )
                .clicked()
            {
                if open {
                    self.audience_win.close(&self.audience);
                } else {
                    self.audience_win.open = true;
                }
            }
            if open {
                let full = self.audience_win.fullscreen;
                let label = if full {
                    "Leave fullscreen"
                } else {
                    "⛶ Fullscreen"
                };
                if ui.button(label).clicked() {
                    self.audience_win
                        .set_fullscreen(&ctx, &self.audience, !full);
                }
            }
        });
        ui.add_space(6.0);
        self.audience_preview(ui);
        ui.add_space(8.0);

        let p = &mut self.look.audience;
        ui.strong("What it says");
        ui.checkbox(&mut p.now_song, "What's being sung, under who's singing");
        ui.checkbox(&mut p.waits, "About how long until each one in line is up");
        ui.checkbox(
            &mut p.songs,
            "The songs of the people in line, not only who",
        )
        .on_hover_text("Off, the next songs stay a surprise.");
        ui.horizontal(|ui| {
            ui.label("Title");
            ui.add(
                egui::TextEdit::singleline(&mut p.title)
                    .char_limit(MAX_TITLE_CHARS)
                    .hint_text("none")
                    .desired_width(260.0),
            );
        });
        ui.add_space(8.0);

        ui.strong("Background");
        let mut picked = None;
        ui.horizontal(|ui| {
            let label = if p.picture.is_some() {
                "🖼 Choose another…"
            } else {
                "🖼 Choose a picture…"
            };
            if ui
                .button(label)
                .on_hover_text(
                    "Its own picture, not the singer screen's. A copy is kept: the file can move.",
                )
                .clicked()
            {
                picked = super::look::picture_dialog().pick_file();
            }
            if p.picture.is_some() && ui.button("Remove").clicked() {
                p.picture = None;
            }
        });
        if p.picture.is_some() {
            ui.checkbox(&mut p.fill, "Fill the screen (the edges may be cut off)");
            ui.horizontal(|ui| {
                ui.label("Brightness");
                ui.add(egui::Slider::new(&mut p.brightness_pct, 10..=100).suffix("%"))
                    .on_hover_text("Dimmer, the names read better over it.");
            });
        }
        if let Some(e) = &self.audience_win.error {
            ui.colored_label(egui::Color32::from_rgb(230, 120, 90), e);
        }
        ui.add_space(8.0);

        let p = &mut self.look.audience;
        ui.strong("QR codes");
        ui.checkbox(&mut p.codes, "Show the codes to sign up");
        ui.add_enabled_ui(p.codes, |ui| {
            ui.checkbox(
                &mut p.codes_during_songs,
                "During songs too, not only between them",
            );
            ui.horizontal(|ui| {
                ui.label("Size");
                ui.add(egui::Slider::new(&mut p.code_size_pct, CODE_SIZE_RANGE).suffix("%"));
            });
        });
        ui.label(
            RichText::new(
                "The same codes as the singer screen (the phone room's, the Wi-Fi's, your request \
                 page's: set up in 📱 Phones), down the right-hand side, whatever the singer screen \
                 does with them.",
            )
            .weak(),
        );
        ui.add_space(8.0);

        ui.strong("Scrolling line");
        ui.checkbox(&mut p.line, "Show a scrolling line along the bottom");
        ui.add_enabled_ui(p.line, |ui| {
            ui.checkbox(&mut p.line_names, "Who's coming up");
            ui.horizontal(|ui| {
                ui.label("Your text");
                ui.add(
                    egui::TextEdit::singleline(&mut p.line_text)
                        .char_limit(MAX_TEXT_CHARS)
                        .hint_text("Happy hour till 9!")
                        .desired_width(320.0),
                );
            });
        });
        ui.add_space(8.0);

        ui.strong("TV edges");
        ui.horizontal(|ui| {
            ui.label("Margin");
            ui.add(egui::Slider::new(&mut p.margin_pct, 0..=display::MAX_MARGIN_PCT).suffix("%"));
        });

        if let Some(from) = picked {
            let res = match self.data_dir() {
                Some(dir) => super::look::import(dir, &from),
                None => Err(super::look::NO_FOLDER.into()),
            };
            match res {
                Ok(stamp) => {
                    self.look.audience.picture = Some(stamp);
                    self.audience_win.error = None;
                }
                Err(e) => self.audience_win.error = Some(e),
            }
        }
    }

    /// The audience screen, small, as it's set now: what it shows if it's
    /// open, made-up singers otherwise.
    fn audience_preview(&mut self, ui: &mut egui::Ui) {
        let w = ui.available_width().min(480.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(w, w * 9.0 / 16.0), egui::Sense::hover());
        let p = self.look.audience.clone();
        let dir = self.data_dir().map(std::path::Path::to_path_buf);
        self.audience_backdrop
            .update(ui.ctx(), dir.as_deref(), p.picture);
        let shown = self.audience.state().view.clone();
        let view = if self.audience_win.open && (shown.now.is_some() || !shown.next.is_empty()) {
            shown
        } else {
            let slot = |names: &str, song: &str, mins: u32| Slot {
                names: names.into(),
                song: Some(song.into()),
                wait: (mins > 0 && p.waits).then(|| audience::wait_text(mins * 60)),
            };
            let mut v = AudienceView {
                now: Some(slot("Ann", "Atomic - Blondie", 0)),
                next: vec![
                    slot("Bo & Cy", "Islands in the Stream - Dolly Parton", 3),
                    slot("Dee", "Dancing Queen - ABBA", 7),
                    slot("Eve", "Valerie - Amy Winehouse", 11),
                ],
                room_open: true,
            };
            if !p.now_song {
                v.now.as_mut().expect("set").song = None;
            }
            if !p.songs {
                v.next.iter_mut().for_each(|s| s.song = None);
            }
            v
        };
        let codes = audience::codes_for(&p, self.song_on(), &self.owned_codes());
        let own = audience::owned_look(&p, self.audience_backdrop.tex.clone());
        let names: Vec<String> = view.next.iter().map(|s| s.names.clone()).collect();
        let line = p.line(&names);
        let look = own.borrowed(line.is_some());
        audience::draw(ui.painter(), rect, &view, &look, &codes.borrowed());
        self.audience_win.preview.set(line.as_deref());
        if self.audience_win.preview.is_on() {
            let band = display::line_band(rect, &look);
            let painter = ui.painter().with_clip_rect(rect);
            self.audience_win
                .preview
                .draw(&painter, band, rect, Instant::now());
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
    }
}
