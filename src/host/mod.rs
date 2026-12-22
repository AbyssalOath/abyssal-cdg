//! Host mode (beta): run a karaoke night from the app that makes the files.
//!
//! Compiled with the `host` Cargo feature (on by default;
//! `--no-default-features` builds the editor alone). Opt-in at runtime: a one-time
//! prompt after the first-launch disclaimer, a "Host" button in the top bar
//! to turn it on later, and "Turn off" / "Turn off and remove Host data" in
//! the Host screen. When it's off, nothing here runs - no library thread,
//! no file watching.
//!
//! The song library: folders scanned recursively and kept up to date by
//! file watching (`worker.rs`), names read from file names (`naming.rs`),
//! stable song numbers and name fixes (`store.rs`), search (`search.rs`),
//! and the library screen (`ui.rs`).
//!
//! Running a night: the singer rotation (`rotation.rs`, saved by
//! `showfile.rs`), the player (`player.rs`), the singer screen
//! (`display.rs`), tied together with the operator's controls in
//! `night.rs`. Background music from folders (`music.rs`) or the host's
//! own music app (`mediactl.rs`); the library cache (`cache.rs`); network
//! folder detection (`netfs.rs`); the songbook (`songbook.rs`, `pdf.rs`).
//! Song requests from guests' phones: the room and its rules (`phones.rs`),
//! the messages (`protocol.rs`), encryption (`e2e.rs`), the connection to
//! the relay (`relay.rs`), the Phones window (`phones_ui.rs`), the QR code
//! (`qr.rs`) and one-click relay setup (`cloudflare.rs`); the relay itself
//! and the phone page are in `relay/`.

pub mod asks;
pub mod asks_ui;
pub mod cache;
pub mod celebrate;
pub mod cloudflare;
pub mod collage;
pub mod display;
pub mod e2e;
pub mod file_types;
pub mod just_play;
pub mod keyshift;
pub mod layout;
pub mod library;
pub mod limiter;
pub mod local;
pub mod look;
pub mod loud_report;
pub mod loudness;
pub mod mediactl;
pub mod music;
pub mod names;
pub mod naming;
pub mod netfs;
pub mod night;
pub mod opened;
pub mod pdf;
pub mod people;
pub mod people_ui;
pub mod phones;
pub mod phones_ui;
pub mod photos;
pub mod pick_ui;
pub mod player;
pub mod popular;
pub mod protocol;
pub mod qr;
pub mod reactions;
pub mod recap;
pub mod recap_ui;
pub mod relay;
pub mod remote;
pub mod remote_ui;
pub mod rotation;
pub mod screen_window;
pub mod search;
pub mod settings;
pub mod shortcuts;
pub mod showfile;
pub mod slides;
pub mod songbook;
pub mod store;
pub mod tap_test;
pub mod to_editor;
pub mod ui;
pub mod wheel;
pub mod worker;
pub mod zipread;

use night::Night;
use settings::{HostSettings, SavedRoot};
use std::path::PathBuf;
use ui::{LibraryView, ViewAction};
use worker::{Cmd, Library, RootConfig};

/// The Host settings window's tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SettingsTab {
    Library,
    Playback,
    Screen,
    Music,
    Phones,
    HostMode,
}

/// What the Host screen asks the rest of the app to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostRequest {
    OpenCodex,
    /// The app's Updates window.
    Updates,
    /// Show the editor with this song in it (the Host screen has already
    /// stepped aside).
    OpenInEditor(to_editor::EditorSource),
}

pub struct HostState {
    data_dir: Option<PathBuf>,
    settings: HostSettings,
    library: Option<Library>,
    /// The night's show and player (while host mode is on).
    night: Option<Night>,
    /// The Host screen is showing (instead of the editor).
    active: bool,
    prompt_open: bool,
    confirm_remove: bool,
    settings_open: bool,
    settings_tab: SettingsTab,
    view: LibraryView,
    songbook: songbook::SongbookWindow,
    phones_win: phones_ui::PhonesWindow,
    requests_win: asks_ui::RequestsWindow,
    recap_win: recap_ui::RecapWindow,
    pick_win: pick_ui::PickWindow,
    /// The editor's recent projects, read when the Host screen opens, for
    /// "Open in the editor" (`to_editor.rs`).
    projects: Vec<to_editor::KnownProject>,
    /// Requests from `apply`, handed over by the next `ui`.
    requests: Vec<HostRequest>,
    /// ▶ Just play, once it's been opened (it needs no Host mode).
    just: Option<just_play::JustPlay>,
    /// The ▶ Just play screen is showing (instead of the editor).
    just_active: bool,
}

impl HostState {
    pub fn new(app_id: &str) -> Self {
        Self::with_data_dir(settings::data_dir(app_id))
    }

    pub fn with_data_dir(data_dir: Option<PathBuf>) -> Self {
        let settings = HostSettings::load_from(data_dir.as_deref());
        #[cfg(not(test))]
        {
            let dir = data_dir.clone();
            std::thread::spawn(move || just_play::JustPlay::refresh_file_types(dir));
        }
        HostState {
            prompt_open: !settings.prompt_shown,
            data_dir,
            settings,
            library: None,
            night: None,
            active: false,
            confirm_remove: false,
            settings_open: false,
            settings_tab: SettingsTab::Library,
            view: LibraryView::default(),
            songbook: Default::default(),
            phones_win: Default::default(),
            requests_win: Default::default(),
            recap_win: Default::default(),
            pick_win: Default::default(),
            projects: Vec::new(),
            requests: Vec::new(),
            just: None,
            just_active: false,
        }
    }

    /// Shows the ▶ Just play screen (made the first time).
    pub fn open_just_play(&mut self) {
        let prefs = &self.settings.player;
        match &mut self.just {
            Some(j) => j.use_prefs(prefs),
            None => self.just = Some(just_play::JustPlay::new(self.data_dir.clone(), prefs)),
        }
        self.just_active = true;
        self.active = false;
    }

    /// The ▶ Just play screen is showing instead of the editor.
    pub fn just_play_active(&self) -> bool {
        self.just_active
    }

    /// Adds karaoke files to ▶ Just play and shows it. With `play`, the
    /// first starts if nothing is playing.
    pub fn just_play_files(&mut self, paths: &[PathBuf], play: bool) {
        self.open_just_play();
        if let Some(j) = &mut self.just {
            j.add(paths, play);
        }
    }

    /// Draws the ▶ Just play screen. Returns true to go back to the editor.
    pub fn just_play_ui(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(j) = &mut self.just else {
            self.just_active = false;
            return true;
        };
        let can_host = self.settings.enabled;
        let mut to_host = false;
        let leave = j.ui(ui, |ui| {
            if can_host
                && ui
                    .button("🎤 Host")
                    .on_hover_text("Switch to Host mode. What's playing here pauses when a singer starts there.")
                    .clicked()
            {
                to_host = true;
            }
        });
        if to_host {
            self.open_screen(&crate::recent::load(crate::APP_ID).projects);
            return false;
        }
        if leave.is_some() {
            self.just_active = false;
            return true;
        }
        false
    }

    /// Shows the Host screen. `recent_projects` is the editor's Recent list,
    /// for finding a song's project.
    pub fn open_screen(&mut self, recent_projects: &[PathBuf]) {
        self.active = true;
        self.just_active = false;
        self.projects = to_editor::known_projects(recent_projects);
    }

    #[cfg(test)]
    pub fn enabled(&self) -> bool {
        self.settings.enabled
    }

    /// The "turn on Host mode?" window is up.
    pub fn prompting(&self) -> bool {
        self.prompt_open
    }

    /// A karaoke night is going on: someone is singing or in line, or
    /// guests' phones can join.
    pub fn night_on(&self) -> bool {
        self.settings.enabled
            && self.night.as_ref().is_some_and(|n| {
                n.phones.room.is_some()
                    || n.show.current().is_some()
                    || n.show.singers().iter().any(|s| !s.queue.is_empty())
            })
    }

    /// The Host screen is showing instead of the editor.
    pub fn is_active(&self) -> bool {
        self.active && self.settings.enabled
    }

    fn save(&self) {
        self.settings.save_to(self.data_dir.as_deref());
    }

    fn root_configs(&self) -> Vec<RootConfig> {
        self.settings
            .roots
            .iter()
            .map(|r| RootConfig {
                path: r.path.clone(),
                order: r.order,
            })
            .collect()
    }

    /// Starts the library thread if host mode is on and it isn't running.
    /// Called every frame; cheap when there's nothing to do.
    pub fn ensure_running(&mut self, ctx: &egui::Context) {
        if self.settings.enabled && self.library.is_none() {
            let ctx = ctx.clone();
            self.library = Some(Library::start(
                self.root_configs(),
                self.data_dir
                    .as_ref()
                    .map(|d| d.join(store::STORE_FILENAME)),
                Some(Box::new(move || ctx.request_repaint())),
            ));
        }
        if self.settings.enabled && self.night.is_none() {
            let mut night = Night::new(
                self.data_dir.clone(),
                self.settings.player.clone(),
                self.settings.music.clone(),
            );
            night.phone_prefs = self.settings.phones.clone();
            night.look = self.settings.screen.clone();
            self.night = Some(night);
        }
        if let Some(n) = &mut self.night {
            // Phones show the songbook's title as the room's name.
            if n.phones.logic.room_name != self.settings.songbook.title {
                n.phones.logic.room_name = self.settings.songbook.title.clone();
            }
        }
    }

    /// Keeps the night running (player, auto-advance, phones, saving)
    /// whether or not the Host screen is showing. No drawing: call it from
    /// eframe's `App::logic`, which also runs while the window is
    /// minimized or hidden behind others (when `ui` doesn't), so phones
    /// can still join, queue and send photos then.
    pub fn logic(&mut self, ctx: &egui::Context) {
        self.ensure_running(ctx);
        let visible = self.is_active();
        if let (Some(night), Some(lib)) = (&mut self.night, &self.library) {
            night.logic(ctx, &lib.snapshot(), visible);
        }
        if let Some(j) = &mut self.just {
            // A karaoke night's song always comes first.
            j.set_blocked(self.night.as_ref().is_some_and(|n| n.song_on()));
            j.logic(ctx);
        }
    }

    /// The singer screen's window, while it's open. Call from `ui`, after
    /// [`Self::logic`].
    pub fn singer_screen(&mut self, ctx: &egui::Context) {
        if let Some(night) = &mut self.night {
            night.show_singer_screen(ctx);
        }
        if let Some(j) = &mut self.just {
            j.show_screen(ctx);
        }
    }

    fn turn_on(&mut self) {
        self.settings.enabled = true;
        self.settings.prompt_shown = true;
        self.prompt_open = false;
        self.save();
    }

    /// Turns host mode off and stops everything it runs. Library settings
    /// are kept, so turning it back on is instant.
    pub fn turn_off(&mut self) {
        self.settings.enabled = false;
        self.active = false;
        self.library = None; // dropping the handle stops the thread
        if let Some(n) = &mut self.night {
            n.shut_down();
        }
        self.night = None;
        self.save();
    }

    /// Turns host mode off and deletes its own files (never song files).
    pub fn turn_off_and_remove_data(&mut self) {
        if let Some(lib) = self.library.take() {
            lib.stop_without_saving();
        }
        if let Some(n) = &mut self.night {
            // Phones are told and disconnected; the QR code stops working.
            n.phones.close();
            n.shut_down();
        }
        if self.settings.phones.cloudflare.is_some() {
            cloudflare::forget_token();
        }
        self.night = None;
        self.active = false;
        self.settings = settings::remove_data(self.data_dir.as_deref());
        self.view = LibraryView::default();
    }

    /// The "Host" button for the editor's top bar: turns host mode on (via
    /// the prompt) or switches to the Host screen.
    pub fn top_bar_button(&mut self, ui: &mut egui::Ui) {
        let hover = if self.settings.enabled {
            "Switch to Host mode: your song library, the singer rotation and the singer screen."
        } else {
            "Host mode (beta): run karaoke nights from Abyssal. Click to learn more and turn it on."
        };
        if ui.button("🎤 Host").on_hover_text(hover).clicked() {
            if self.settings.enabled {
                let recent = crate::recent::load(crate::APP_ID);
                self.open_screen(&recent.projects);
            } else {
                self.prompt_open = true;
            }
        }
    }

    /// The one-time "turn on Host mode?" prompt (also opened by the Host
    /// button while host mode is off). `blocked` while another first-launch
    /// window (the disclaimer) is showing, so they never stack.
    pub fn draw_prompt(&mut self, ctx: &egui::Context, blocked: bool) {
        if !self.prompt_open || blocked {
            return;
        }
        let mut decided = None;
        egui::Window::new("Host mode (beta)")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_max_width(460.0);
                ui.label(
                    "Abyssal can also host karaoke nights: point it at the folder with your \
                     karaoke files and it keeps a searchable song library, runs the singer \
                     rotation and plays the songs on a TV or projector. Song requests from \
                     guests' phones are on the way.",
                );
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(
                        "Just making karaoke files? You don't need it. You can turn it on or off \
                         any time with the 🎤 Host button at the top.",
                    )
                    .weak(),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Turn on Host mode").clicked() {
                        decided = Some(true);
                    }
                    if ui.button("Not now").clicked() {
                        decided = Some(false);
                    }
                });
            });
        match decided {
            Some(true) => {
                self.turn_on();
                self.open_screen(&crate::recent::load(crate::APP_ID).projects);
            }
            Some(false) => {
                self.settings.prompt_shown = true;
                self.prompt_open = false;
                self.save();
            }
            None => {}
        }
    }

    /// Draws the whole Host screen. Returns requests for the rest of the app.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> Vec<HostRequest> {
        let mut requests = Vec::new();
        self.ensure_running(ui.ctx());
        egui::Panel::top("host_top").show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.heading("Abyssal CDG Creator");
                ui.label(egui::RichText::new("Host mode (beta)").weak());
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui
                    .button("✏ Create")
                    .on_hover_text("Back to making karaoke files. Nothing in Host mode is lost.")
                    .clicked()
                {
                    self.active = false;
                }
                ui.separator();
                if ui.button("📖 Codex").clicked() {
                    requests.push(HostRequest::OpenCodex);
                }
                if ui
                    .button("⚙ Host settings")
                    .on_hover_text(
                        "Library folders, sound output, background music, turning Host mode off.",
                    )
                    .clicked()
                {
                    self.settings_open = true;
                }
                if let Some(n) = &mut self.night {
                    self.phones_win.button(ui, n);
                    self.requests_win.button(ui, &n.asks);
                    self.recap_win.button(ui, n);
                    self.pick_win.button(ui);
                }
                ui.label(egui::RichText::new("⌨ Shortcuts").weak())
                    .on_hover_text(shortcuts::help());
            });
            ui.add_space(4.0);
        });
        let (index, status) = match &self.library {
            Some(lib) => (lib.snapshot(), lib.status()),
            None => (Default::default(), Default::default()),
        };
        let mut singers = Vec::new();
        let mut sung = std::sync::Arc::default();
        if let Some(n) = &mut self.night {
            n.keyboard(ui.ctx(), &index);
            egui::Panel::top("host_transport").show(ui, |ui| {
                ui.add_space(4.0);
                n.transport_ui(ui, &index);
                ui.add_space(4.0);
            });
            phones_ui::door_banner(ui, n);
            egui::Panel::right("host_rotation")
                .resizable(true)
                .default_size(340.0)
                .min_size(260.0)
                .show(ui, |ui| {
                    ui.add_space(4.0);
                    n.rotation_ui(ui, &index);
                });
            singers = n.singer_names();
            sung = n.sung(&index);
        }
        let mut actions = Vec::new();
        egui::CentralPanel::default().show(ui, |ui| {
            actions = self.view.show(
                ui,
                &index,
                &status,
                &self.settings.roots,
                &singers,
                &self.projects,
                &sung,
            );
        });
        for a in actions {
            self.apply(a);
        }
        if let Some(n) = &mut self.night {
            let asks_on = self.settings.phones.asks;
            self.requests_win.ui(ui.ctx(), &mut n.asks, asks_on);
            let room = &self.settings.songbook.title;
            self.recap_win.ui(ui.ctx(), n, room);
            self.pick_win.ui(ui.ctx(), n, &index);
            if self.phones_win.ui(ui.ctx(), n, &mut self.settings.phones)
                && !ui.ctx().input(|i| i.pointer.any_down())
            {
                self.save();
            }
        }
        if std::mem::take(&mut self.phones_win.want_settings) {
            self.settings_open = true;
            self.settings_tab = SettingsTab::Phones;
        }
        self.draw_settings(ui.ctx(), &status);
        if self
            .songbook
            .ui(ui.ctx(), &mut self.settings.songbook, &index)
            && !ui.ctx().input(|i| i.pointer.any_down())
        {
            self.save();
        }
        self.sync_prefs(ui.ctx());
        self.draw_remove_confirm(ui.ctx());
        // Requests from `apply` this frame (it may have just hidden this
        // screen, so there's no next frame to hand them over in).
        requests.append(&mut self.requests);
        requests
    }

    /// Saves player and music settings changed in the Host screen (once a
    /// slider is let go, not on every step of a drag).
    fn sync_prefs(&mut self, ctx: &egui::Context) {
        let Some(n) = &self.night else { return };
        let changed = n.prefs() != &self.settings.player
            || n.music_prefs != self.settings.music
            || n.look != self.settings.screen;
        if changed && !ctx.input(|i| i.pointer.any_down()) {
            self.settings.player = n.prefs().clone();
            self.settings.music = n.music_prefs.clone();
            self.settings.screen = n.look.clone();
            self.save();
        }
    }

    /// The Host settings window.
    fn draw_settings(&mut self, ctx: &egui::Context, status: &worker::Status) {
        if !self.settings_open {
            return;
        }
        let mut open = true;
        let mut actions = Vec::new();
        let mut phones_changed = false;
        egui::Window::new("Host settings")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([560.0, 420.0])
            // Same size on every tab (no jumping about when switching).
            .min_width(560.0)
            .min_height(360.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for (tab, label) in [
                        (SettingsTab::Library, "📁 Library"),
                        (SettingsTab::Playback, "🔈 Playback"),
                        (SettingsTab::Screen, "📺 Singer screen"),
                        (SettingsTab::Music, "🎵 Background music"),
                        (SettingsTab::Phones, "📱 Phones"),
                        (SettingsTab::HostMode, "🎤 Host mode"),
                    ] {
                        ui.selectable_value(&mut self.settings_tab, tab, label);
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .show(ui, |ui| match self.settings_tab {
                        SettingsTab::Library => {
                            ui.strong("Karaoke folders");
                            self.view
                                .folders_ui(ui, &self.settings.roots, status, &mut actions);
                        }
                        SettingsTab::Playback => {
                            if let Some(n) = &mut self.night {
                                n.playback_settings(ui);
                                let library = self.library.as_ref().map(|l| l.snapshot());
                                let soften = n.prefs.soften_peaks;
                                n.loud_report.ui(ui, library.as_deref(), soften);
                            }
                        }
                        SettingsTab::Screen => {
                            if let Some(n) = &mut self.night {
                                n.look_settings(ui);
                            }
                        }
                        SettingsTab::Music => {
                            if let Some(n) = &mut self.night {
                                n.music_settings(ui);
                            }
                        }
                        SettingsTab::Phones => {
                            // A local room switched to during an outage
                            // isn't the settings' room: no "applies next
                            // time" note for it.
                            let open = self
                                .night
                                .as_ref()
                                .filter(|n| !n.phones.relay_room_waiting())
                                .and_then(|n| n.phones.room.clone());
                            if self.phones_win.settings_ui(
                                ui,
                                &mut self.settings.phones,
                                open.as_ref(),
                            ) {
                                if let Some(n) = &mut self.night {
                                    n.phone_prefs = self.settings.phones.clone();
                                }
                                phones_changed = true;
                            }
                        }
                        SettingsTab::HostMode => {
                            ui.label(
                                "Turning Host mode off hides it and stops everything it runs. \
                                 Your library folders and settings are kept.",
                            );
                            if ui.button("Turn off Host mode").clicked() {
                                self.turn_off();
                            }
                            ui.add_space(8.0);
                            ui.label(
                                "Or also delete Host mode's saved data: song numbers, name \
                                 fixes, tonight's show, past nights' recaps and these settings. Your song and music \
                                 files are never touched.",
                            );
                            if ui.button("Turn off and remove Host data…").clicked() {
                                self.confirm_remove = true;
                            }
                            ui.add_space(8.0);
                            if ui
                                .button("⬆ Updates…")
                                .on_hover_text("Which version you have, and whether there's a newer one.")
                                .clicked()
                            {
                                self.requests.push(HostRequest::Updates);
                            }
                        }
                    });
            });
        if !open || !self.settings.enabled {
            self.settings_open = false;
        }
        if phones_changed {
            self.save();
        }
        for a in actions {
            self.apply(a);
        }
    }

    fn draw_remove_confirm(&mut self, ctx: &egui::Context) {
        if !self.confirm_remove {
            return;
        }
        egui::Window::new("Remove Host data?")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label(
                    "This turns Host mode off and deletes its saved data: the karaoke and \
                     music folder lists, song numbers, names you fixed by hand, tonight's \
                     show, past nights' recaps and Host settings.",
                );
                ui.label(
                    egui::RichText::new("Your song and music files are not touched.").strong(),
                );
                ui.horizontal(|ui| {
                    if ui.button("Remove Host data").clicked() {
                        self.turn_off_and_remove_data();
                        self.confirm_remove = false;
                    }
                    if ui.button("Cancel").clicked() {
                        self.confirm_remove = false;
                    }
                });
            });
    }

    /// Applies a library-view action: updates and saves settings, and tells
    /// the library thread.
    pub fn apply(&mut self, action: ViewAction) {
        let mut roots_changed = false;
        match action {
            ViewAction::AddRoot(path) => {
                if !self.settings.roots.iter().any(|r| r.path == path) {
                    self.settings.roots.push(SavedRoot {
                        path,
                        order: naming::NameOrder::ArtistTitle,
                        confirmed: false,
                    });
                    roots_changed = true;
                }
            }
            ViewAction::RemoveRoot(i) => {
                if i < self.settings.roots.len() {
                    self.settings.roots.remove(i);
                    roots_changed = true;
                }
            }
            ViewAction::SetOrder(i, order) => {
                if let Some(r) = self.settings.roots.get_mut(i) {
                    r.order = order;
                    roots_changed = true;
                }
            }
            ViewAction::ConfirmRoot(i) => {
                if let Some(r) = self.settings.roots.get_mut(i) {
                    r.confirmed = true;
                }
            }
            ViewAction::RescanAll => self.send(Cmd::RescanAll),
            ViewAction::SetNameOverride(id, o) => self.send(Cmd::SetNameOverride(id, o)),
            ViewAction::SetFolderSwap(f, s) => self.send(Cmd::SetFolderSwap(f, s)),
            ViewAction::QueueFor(id, singer) => {
                if let (Some(n), Some(lib)) = (&mut self.night, &self.library) {
                    n.queue_by_id(singer, &id, &lib.snapshot());
                }
            }
            ViewAction::Songbook => self.songbook.open = true,
            ViewAction::OpenInEditor(source) => {
                self.active = false;
                self.requests.push(HostRequest::OpenInEditor(source));
            }
            ViewAction::OpenSettings => {
                self.settings_open = true;
                self.settings_tab = SettingsTab::Library;
            }
            ViewAction::QueueForNew(id) => {
                if let (Some(n), Some(lib)) = (&mut self.night, &self.library) {
                    n.queue_for_new_singer(&id, &lib.snapshot());
                }
            }
        }
        self.save();
        if roots_changed {
            self.send(Cmd::SetRoots(self.root_configs()));
        }
    }

    fn send(&self, cmd: Cmd) {
        if let Some(lib) = &self.library {
            lib.send(cmd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use library::tests::TempDir;

    #[test]
    fn opt_in_flow() {
        let d = TempDir::new("optin");
        let mut h = HostState::with_data_dir(Some(d.0.clone()));
        // First launch: prompt pending, off, nothing running.
        assert!(h.prompt_open && !h.enabled() && !h.is_active());
        // "Not now": remembered, stays off.
        h.settings.prompt_shown = true;
        h.prompt_open = false;
        h.save();
        let mut h = HostState::with_data_dir(Some(d.0.clone()));
        assert!(!h.prompt_open && !h.enabled());
        // Turned on later: remembered.
        h.turn_on();
        let mut h = HostState::with_data_dir(Some(d.0.clone()));
        assert!(h.enabled() && !h.prompt_open);
        // Turned off: library stops, setting remembered, roots kept.
        h.apply(ViewAction::AddRoot(d.0.join("songs")));
        h.turn_off();
        assert!(h.library.is_none());
        let h2 = HostState::with_data_dir(Some(d.0.clone()));
        assert!(!h2.enabled());
        assert_eq!(h2.settings.roots.len(), 1);
    }

    #[test]
    fn nothing_runs_while_off() {
        let d = TempDir::new("off");
        let mut h = HostState::with_data_dir(Some(d.0.clone()));
        let ctx = egui::Context::default();
        h.ensure_running(&ctx);
        assert!(h.library.is_none(), "off: no library thread");
        h.turn_on();
        h.ensure_running(&ctx);
        assert!(h.library.is_some());
        h.turn_off_and_remove_data();
        assert!(h.library.is_none() && !h.enabled() && h.settings.roots.is_empty());
        // The library thread has really stopped: it doesn't write its
        // song numbers back after they were deleted.
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!d.0.join(store::STORE_FILENAME).exists());
        assert!(
            !h.prompt_open,
            "removing data doesn't bring the prompt back"
        );
    }

    /// A venue-sized library: 50,000 songs in 2,500 artist folders. Times
    /// the first scan, searching, and drawing the screen. Not run in CI
    /// (it's slow in debug builds); run it with:
    /// `cargo test --release --features host -- --ignored big_library --nocapture`
    #[test]
    #[ignore]
    fn big_library() {
        use std::time::{Duration, Instant};
        let d = TempDir::new("big");
        let lib_dir = d.0.join("lib");
        let t = Instant::now();
        for a in 0..2_500 {
            let artist = format!("Artist {a:04}");
            let dir = lib_dir.join(&artist);
            std::fs::create_dir_all(&dir).unwrap();
            for s in 0..20 {
                std::fs::write(
                    dir.join(format!("{artist} - Song number {s:02} for {a}.mp4")),
                    [0u8; 1],
                )
                .unwrap();
            }
        }
        eprintln!("created 50,000 files in {:.1?}", t.elapsed());

        let t = Instant::now();
        let lib = Library::start(
            vec![RootConfig {
                path: lib_dir.clone(),
                order: naming::NameOrder::ArtistTitle,
            }],
            None,
            None,
        );
        while lib.snapshot().songs.len() < 50_000 || lib.status().scanning {
            // 0.65 s on the dev machine; was 4.6 s with a quadratic bug.
            assert!(t.elapsed() < Duration::from_secs(10), "scan too slow");
            std::thread::sleep(Duration::from_millis(20));
        }
        let scan = t.elapsed();
        eprintln!("first full scan: {scan:.2?}");

        // A change while open: how long until it shows (includes the
        // watcher's 500 ms wait for changes to settle).
        for (what, change) in [
            (
                "added",
                Box::new(|| {
                    std::fs::write(
                        lib_dir.join("Artist 1234/Artist 1234 - New one.mp4"),
                        [1u8; 2],
                    )
                    .unwrap()
                }) as Box<dyn Fn()>,
            ),
            (
                "renamed",
                Box::new(|| {
                    std::fs::rename(
                        lib_dir.join("Artist 1234/Artist 1234 - New one.mp4"),
                        lib_dir.join("Artist 1234/Artist 1234 - Renamed one.mp4"),
                    )
                    .unwrap()
                }),
            ),
        ] {
            let before = lib.snapshot().generation;
            let t = Instant::now();
            change();
            let want = if what == "added" {
                "New one"
            } else {
                "Renamed one"
            };
            while !lib.snapshot().songs.iter().any(|s| s.title == want)
                || lib.snapshot().generation == before
            {
                assert!(
                    t.elapsed() < Duration::from_secs(10),
                    "{what} never showed up"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            eprintln!("{what} file showed up after {:.0?}", t.elapsed());
        }

        // Rebuilding the index alone (no disk): a name fix.
        let before = lib.snapshot().generation;
        let t = Instant::now();
        lib.send(Cmd::SetFolderSwap(lib_dir.join("Artist 0001"), true));
        while lib.snapshot().generation == before {
            std::thread::sleep(Duration::from_millis(1));
        }
        eprintln!("index rebuild: {:.0?}", t.elapsed());

        let ix = lib.snapshot();
        for q in [
            "",
            "a",
            "song 07",
            "artist 1234",
            "31337",
            "nothing matches this",
        ] {
            let t = Instant::now();
            let rows = ui::filter_sort(&ix, q, ui::SortCol::Artist, true);
            eprintln!(
                "search {q:?}: {} results in {:.1?}",
                rows.len(),
                t.elapsed()
            );
        }

        let ctx = egui::Context::default();
        let mut view = LibraryView::default();
        let status = lib.status();
        let mut frame = || {
            let t = Instant::now();
            let mut out = ctx.run_ui(Default::default(), |ui| {
                let _ = view.show(ui, &ix, &status, &[], &[], &[], &Default::default());
            });
            out.textures_delta.clear();
            t.elapsed()
        };
        let first = frame();
        let mut steady = Duration::ZERO;
        for _ in 0..20 {
            steady = steady.max(frame());
        }
        eprintln!("draw: first frame {first:.1?}, worst of next 20 {steady:.1?}");
        assert!(
            steady < Duration::from_millis(16),
            "a frame of the library view must fit in 60 fps"
        );
    }

    /// Draws the Host screen in a real egui frame (no window) to catch
    /// panics in the UI code, with a real library underneath.
    #[test]
    fn host_screen_draws() {
        let d = TempDir::new("draw");
        d.file("songs/Queen/Queen - One Vision.mp4", b"v");
        d.file("songs/Toto - Africa.cdg", b"c");
        let mut h = HostState::with_data_dir(Some(d.0.join("data")));
        h.turn_on();
        h.active = true;
        h.apply(ViewAction::AddRoot(d.0.join("songs")));
        let ctx = egui::Context::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                let _ = h.ui(ui);
                h.draw_prompt(ui.ctx(), false);
            });
            out.textures_delta.clear(); // egui 0.37 panics on unapplied ones
            let n = h
                .library
                .as_ref()
                .map(|l| l.snapshot().songs.len())
                .unwrap_or(0);
            if n == 2 || std::time::Instant::now() > deadline {
                assert_eq!(n, 2);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        // One more frame with songs in the table and the preview showing.
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let _ = h.ui(ui);
        });
        out.textures_delta.clear();
    }
}
