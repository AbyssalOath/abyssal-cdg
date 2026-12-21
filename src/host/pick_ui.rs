//! The 🎡 Pick window: spin a wheel of names (or numbers) on the singer
//! screen to pick someone at random (see `wheel.rs`). Who's on it: the
//! singers here tonight, any names the host adds, or the numbers 1 to N
//! for a gift draw. Picks can be left out of the next spin, so spinning
//! again goes on down the list. A second spin can pick a song for whoever
//! it lands on. Nothing here touches the rotation, until the host presses
//! the button that adds that song.

use super::night::Night;
use super::rotation::SongRef;
use super::worker::LibraryIndex;
use egui::RichText;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The room gets to read the name before the songs come up.
const NAME_SHOWS: Duration = Duration::from_millis(2500);

/// The song picked for the winner.
struct SongPick {
    song: SongRef,
    /// The reel has stopped on it.
    landed: bool,
    added: bool,
}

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
    /// Pick a song for them too.
    with_song: bool,
    /// When to spin the songs: a moment after the name has landed.
    songs_at: Option<Instant>,
    song: Option<SongPick>,
    /// Songs this winner didn't want.
    passed: Vec<PathBuf>,
    /// There was no song left to pick.
    no_songs: bool,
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
            with_song: false,
            songs_at: None,
            song: None,
            passed: Vec::new(),
            no_songs: false,
        }
    }
}

impl PickWindow {
    /// Forgets the winner and their song.
    fn clear_winner(&mut self) {
        self.winner = None;
        self.songs_at = None;
        self.song = None;
        self.passed.clear();
        self.no_songs = false;
    }

    /// Moves on when a spin stops: the winner counts as picked, then (if
    /// wanted) the songs spin. Returns how long until there's more to do.
    fn tick(&mut self, night: &mut Night, index: &LibraryIndex, now: Instant) -> Option<Duration> {
        match night.pick_landed() {
            // A song started, and took the screen.
            None => {
                self.songs_at = None;
                self.song.take_if(|s| !s.landed);
            }
            Some(false) => {}
            Some(true) => {
                if let Some(s) = &mut self.song {
                    s.landed = true;
                } else if let Some((name, counted)) = &mut self.winner {
                    if !*counted {
                        *counted = true;
                        self.picked.push(name.clone());
                        if self.with_song && self.mode == Mode::Names {
                            self.songs_at = Some(now + NAME_SHOWS);
                        }
                    }
                }
            }
        }
        let wait = self.songs_at?.saturating_duration_since(now);
        if !wait.is_zero() {
            return Some(wait);
        }
        self.songs_at = None;
        self.spin_songs(night, index);
        // Nothing else may be drawing: this gets it moving.
        Some(Duration::ZERO)
    }

    fn spin_songs(&mut self, night: &mut Night, index: &LibraryIndex) {
        let Some((who, _)) = &self.winner else { return };
        let song = night.start_song_pick(index, who, &self.passed);
        self.no_songs = song.is_none() && night.can_pick();
        if let Some(song) = song {
            self.song = Some(SongPick {
                song,
                landed: false,
                added: false,
            });
        }
    }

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

    pub fn ui(&mut self, ctx: &egui::Context, night: &mut Night, index: &LibraryIndex) {
        if !self.open {
            if night.pick_landed().is_some() {
                night.end_pick();
            }
            self.clear_winner();
            return;
        }
        if let Some(wait) = self.tick(night, index, Instant::now()) {
            ctx.request_repaint_after(wait);
        }
        let mut open = self.open;
        egui::Window::new("🎡 Pick someone at random")
            .open(&mut open)
            .resizable(false)
            .default_width(360.0)
            .show(ctx, |ui| self.contents(ui, night, index));
        if !open {
            self.open = false;
            night.end_pick();
            self.clear_winner();
        }
    }

    fn contents(&mut self, ui: &mut egui::Ui, night: &mut Night, index: &LibraryIndex) {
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
            if self.mode == Mode::Names {
                ui.add_enabled(
                    !index.songs.is_empty(),
                    egui::Checkbox::new(&mut self.with_song, "🎵 Pick a song for them too"),
                )
                .on_hover_text(
                    "After the name, a second spin picks a song from your whole library, \
                     leaving out any that were sung tonight or are in line. You choose \
                     whether to add it to their songs.",
                )
                .on_disabled_hover_text("Add your karaoke folder first: there are no songs yet.");
            }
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
                self.clear_winner();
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
                self.clear_winner();
            }
        });
        if self.song.as_ref().is_some_and(|s| s.landed) {
            return self.song_ui(ui, night, index);
        }
        match (&self.winner, spinning) {
            (Some(_), true) => {
                ui.label("Spinning…");
            }
            (Some((name, _)), false) if showing => {
                ui.label(RichText::new(format!("Picked: {name}")).strong().size(18.0));
                if self.songs_at.is_some() {
                    ui.label("Now a song for them…");
                } else if self.no_songs {
                    ui.label(
                        "No song to pick: everything in your library was sung tonight or is in \
                         line.",
                    );
                }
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

    /// The song it landed on, and what to do with it.
    fn song_ui(&mut self, ui: &mut egui::Ui, night: &mut Night, index: &LibraryIndex) {
        let (Some((who, _)), Some(pick)) = (&self.winner, &mut self.song) else {
            return;
        };
        ui.label(RichText::new(format!("Picked: {who}")).strong().size(18.0));
        let artist = match pick.song.artist.trim() {
            "" => String::new(),
            a => format!(" - {a}"),
        };
        ui.label(
            RichText::new(format!("🎵 {}{artist}", pick.song.title))
                .strong()
                .size(16.0),
        );
        let mut again = false;
        ui.horizontal(|ui| {
            if pick.added {
                ui.label(format!("✔ Added to {who}'s songs."));
                return;
            }
            // (Someone the host typed in may not be a singer yet.)
            let singer = night.show.singer_named(who);
            let label = match singer {
                Some(_) => format!("➕ Add to {who}'s songs"),
                None => format!("➕ Add {who} as a singer with this song"),
            };
            if ui.button(label).clicked() {
                match night.show.singer_or_add(who) {
                    Ok(id) => {
                        night.queue(id, pick.song.clone());
                        pick.added = true;
                    }
                    Err(e) => night.warn(e.to_string()),
                }
            }
            again = ui
                .add_enabled(
                    night.can_pick(),
                    egui::Button::new("🎵 Spin the song again"),
                )
                .on_hover_text("For a song they can't sing. It won't come up for them again.")
                .on_disabled_hover_text("Between songs only.")
                .clicked();
        });
        if again {
            self.passed.push(pick.song.id.clone());
            self.song = None;
            self.spin_songs(night, index);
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
                "Singers who are away are left out. Picking doesn't change the rotation by itself.",
            )
            .weak(),
        );
    }
}
