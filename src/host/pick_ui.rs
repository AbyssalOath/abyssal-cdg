//! The 🎡 Pick window: spin a wheel of names (or numbers) on the singer
//! screen to pick someone at random (see `wheel.rs`). Who's on it: the
//! singers here tonight, any names the host adds, or the numbers 1 to N
//! for a gift draw. Picks can be left out of the next spin, so spinning
//! again goes on down the list. Nothing here touches the rotation.

use super::night::Night;
use egui::RichText;
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Names,
    Numbers,
}

pub struct PickWindow {
    pub open: bool,
    mode: Mode,
    /// Singers the host unticked.
    left_out: BTreeSet<String>,
    /// Names added that aren't singers.
    extra: Vec<String>,
    new_name: String,
    /// Numbers mode: 1 to this.
    count: u32,
    /// Leave out who was already picked.
    no_repeats: bool,
    /// Picked so far, in order.
    picked: Vec<String>,
    heading: String,
    /// Who the spin on screen lands on, and whether it's been added to
    /// `picked`.
    winner: Option<(String, bool)>,
}

const NAMES_HEADING: &str = "Who's it going to be?";
const NUMBERS_HEADING: &str = "Drawing a number";

impl Default for PickWindow {
    fn default() -> Self {
        PickWindow {
            open: false,
            mode: Mode::Names,
            left_out: BTreeSet::new(),
            extra: Vec::new(),
            new_name: String::new(),
            count: 10,
            no_repeats: true,
            picked: Vec::new(),
            heading: NAMES_HEADING.to_string(),
            winner: None,
        }
    }
}

impl PickWindow {
    /// The top bar's button.
    pub fn button(&mut self, ui: &mut egui::Ui) {
        if ui
            .button("🎡 Pick")
            .on_hover_text(
                "Pick someone at random on the singer screen: a wheel of names that spins and \
                 ticks to a stop. For who sings next, door prizes, dares, or a gift draw.",
            )
            .clicked()
        {
            self.open = !self.open;
        }
    }

    /// Who'd be on the wheel now.
    fn entries(&self, night: &Night) -> Vec<String> {
        let all: Vec<String> = match self.mode {
            Mode::Names => {
                let mut v: Vec<String> = night
                    .pick_candidates()
                    .into_iter()
                    .filter(|n| !self.left_out.contains(n))
                    .collect();
                for e in &self.extra {
                    if !v.contains(e) {
                        v.push(e.clone());
                    }
                }
                v
            }
            Mode::Numbers => (1..=self.count.max(1)).map(|i| i.to_string()).collect(),
        };
        if self.no_repeats {
            all.into_iter()
                .filter(|n| !self.picked.contains(n))
                .collect()
        } else {
            all
        }
    }

    pub fn ui(&mut self, ctx: &egui::Context, night: &mut Night) {
        if !self.open {
            if night.pick_landed().is_some() {
                night.end_pick();
                self.winner = None;
            }
            return;
        }
        // Once it stops, the winner counts as picked.
        if night.pick_landed() == Some(true) {
            if let Some((name, counted)) = &mut self.winner {
                if !*counted {
                    *counted = true;
                    self.picked.push(name.clone());
                }
            }
        }
        let mut open = self.open;
        egui::Window::new("🎡 Pick someone at random")
            .open(&mut open)
            .resizable(false)
            .default_width(360.0)
            .show(ctx, |ui| self.contents(ui, night));
        if !open {
            self.open = false;
            night.end_pick();
            self.winner = None;
        }
    }

    fn contents(&mut self, ui: &mut egui::Ui, night: &mut Night) {
        let spinning = night.pick_landed() == Some(false);
        let showing = night.pick_landed().is_some();
        ui.add_enabled_ui(!spinning, |ui| {
            ui.horizontal(|ui| {
                let before = self.mode;
                ui.selectable_value(&mut self.mode, Mode::Names, "Names");
                ui.selectable_value(&mut self.mode, Mode::Numbers, "Numbers (gift draw)");
                if self.mode != before {
                    // Picks of names and of numbers don't mix.
                    self.picked.clear();
                    let old = if before == Mode::Names {
                        NAMES_HEADING
                    } else {
                        NUMBERS_HEADING
                    };
                    if self.heading == old {
                        self.heading = match self.mode {
                            Mode::Names => NAMES_HEADING,
                            Mode::Numbers => NUMBERS_HEADING,
                        }
                        .to_string();
                    }
                }
            });
            match self.mode {
                Mode::Names => self.names_ui(ui, night),
                Mode::Numbers => {
                    ui.horizontal(|ui| {
                        ui.label("Numbers 1 to");
                        ui.add(egui::DragValue::new(&mut self.count).range(2..=200));
                    });
                    ui.label(
                        RichText::new(
                            "Give everyone a number. Spin once per person to draw the order.",
                        )
                        .weak(),
                    );
                }
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("On the screen:");
                ui.text_edit_singleline(&mut self.heading);
            });
            ui.checkbox(&mut self.no_repeats, "Leave out who's been picked")
                .on_hover_text(
                    "Each spin leaves out everyone picked so far, so spinning again goes on down \
                     the list. Untick to let anyone come up again.",
                );
        });
        if !self.picked.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("Picked so far: {}", self.picked.join(", "))).weak(),
                );
                if ui
                    .add_enabled(!spinning, egui::Button::new("Start over").small())
                    .clicked()
                {
                    self.picked.clear();
                }
            });
        }
        ui.separator();

        let entries = self.entries(night);
        let can = night.can_pick();
        ui.horizontal(|ui| {
            let label = if showing {
                "🎡 Spin again"
            } else {
                "🎡 Spin"
            };
            let enabled = can && !spinning && !entries.is_empty();
            let mut b = ui.add_enabled(enabled, egui::Button::new(RichText::new(label).strong()));
            b = if !can {
                b.on_disabled_hover_text("Between songs only: the wheel takes the singer screen.")
            } else if entries.is_empty() {
                b.on_disabled_hover_text("No one left to pick.")
            } else {
                b.on_hover_text(format!(
                    "{} on the {}.",
                    entries.len(),
                    if entries.len() <= super::wheel::WHEEL_MAX {
                        "wheel"
                    } else {
                        "reel (too many for a wheel)"
                    }
                ))
            };
            if b.clicked() {
                let earlier = if self.no_repeats {
                    self.picked.clone()
                } else {
                    Vec::new()
                };
                let heading = self.heading.trim().to_string();
                self.winner = night
                    .start_pick(entries.clone(), heading, earlier)
                    .map(|w| (w, false));
            }
            if showing
                && ui
                    .button("Done")
                    .on_hover_text("Take the wheel off the singer screen.")
                    .clicked()
            {
                night.end_pick();
                self.winner = None;
            }
        });
        match (&self.winner, spinning) {
            (Some(_), true) => {
                ui.label("Spinning…");
            }
            (Some((name, _)), false) if showing => {
                ui.label(RichText::new(format!("Picked: {name}")).strong().size(18.0));
            }
            _ if !can => {
                ui.label(RichText::new("Between songs only.").weak());
            }
            _ => {
                ui.label(
                    RichText::new(format!(
                        "{} on the {}. It stays on the screen until you press Done.",
                        entries.len(),
                        if entries.len() <= super::wheel::WHEEL_MAX {
                            "wheel"
                        } else {
                            "reel"
                        }
                    ))
                    .weak(),
                );
            }
        }
    }

    fn names_ui(&mut self, ui: &mut egui::Ui, night: &Night) {
        let singers = night.pick_candidates();
        if singers.is_empty() && self.extra.is_empty() {
            ui.label(RichText::new("No singers here yet: add names below.").weak());
        }
        egui::ScrollArea::vertical()
            .max_height(220.0)
            .show(ui, |ui| {
                for name in &singers {
                    let mut on = !self.left_out.contains(name);
                    if ui.checkbox(&mut on, name).changed() {
                        if on {
                            self.left_out.remove(name);
                        } else {
                            self.left_out.insert(name.clone());
                        }
                    }
                }
                let mut remove = None;
                for (i, name) in self.extra.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(format!("+ {name}"));
                        if ui
                            .small_button("✖")
                            .on_hover_text("Take off the wheel")
                            .clicked()
                        {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    self.extra.remove(i);
                }
            });
        ui.horizontal(|ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.new_name)
                    .hint_text("Add someone who isn't singing")
                    .desired_width(200.0),
            );
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui.button("Add").clicked() || enter) && !self.new_name.trim().is_empty() {
                let name = self.new_name.trim().to_string();
                if !self.extra.contains(&name) {
                    self.extra.push(name);
                }
                self.new_name.clear();
            }
        });
        ui.label(
            RichText::new(
                "Singers who are away are left out. Picking doesn't change the rotation.",
            )
            .weak(),
        );
    }
}
