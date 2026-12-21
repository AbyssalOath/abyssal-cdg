//! The Host screen's library view: library folders, the first-scan
//! "does this look right?" preview, the status line, search, and the song
//! table (sortable, with right-click name fixes).
//!
//! Drawing only - it reads the library's latest snapshot and returns
//! [`ViewAction`]s; `mod.rs` applies them (settings + library commands).

use super::library::NameOverride;
use super::naming::NameOrder;
use super::popular::Sung;
use super::search::Query;
use super::settings::SavedRoot;
use super::worker::{LibraryIndex, Song, Status};
use egui_extras::{Column, TableBuilder};
use std::path::PathBuf;

/// Something the user asked for in the library view.
#[derive(Clone, Debug, PartialEq)]
pub enum ViewAction {
    AddRoot(PathBuf),
    RemoveRoot(usize),
    SetOrder(usize, NameOrder),
    ConfirmRoot(usize),
    RescanAll,
    SetNameOverride(PathBuf, Option<NameOverride>),
    SetFolderSwap(PathBuf, bool),
    /// Queue this song for a singer.
    QueueFor(PathBuf, super::rotation::SingerId),
    /// Queue this song for someone not in the rotation yet.
    QueueForNew(PathBuf),
    /// Open the Host settings window.
    OpenSettings,
    /// Open the Songbook window.
    Songbook,
    /// Take this song to the editor.
    OpenInEditor(super::to_editor::EditorSource),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortCol {
    Number,
    Artist,
    Title,
    Format,
    Folder,
    /// How often it's been sung here (sorted by [`LibraryView::show`]).
    Sung,
}

struct EditDialog {
    id: PathBuf,
    artist: String,
    title: String,
}

pub struct LibraryView {
    query: String,
    sort: SortCol,
    ascending: bool,
    /// Only songs that are in the library more than once.
    dups_only: bool,
    /// Popular here: only songs that have been sung. Has the sorting from
    /// before, to go back to.
    popular: Option<(SortCol, bool)>,
    /// (generation, query, sort, ascending, dups_only, popular, the
    /// [`Sung`]'s version) the `rows` were built for.
    cache_key: Option<(u64, String, SortCol, bool, bool, bool, u64)>,
    /// Indexes into the snapshot's songs, filtered and sorted.
    rows: Vec<usize>,
    /// (generation, how many songs have copies).
    dup_count: (u64, usize),
    editing: Option<EditDialog>,
}

impl Default for LibraryView {
    fn default() -> Self {
        LibraryView {
            query: String::new(),
            sort: SortCol::Artist,
            ascending: true,
            dups_only: false,
            popular: None,
            cache_key: None,
            rows: Vec::new(),
            dup_count: (0, 0),
            editing: None,
        }
    }
}

/// Filters by `query` and sorts. With a search, best matches come first
/// (song number, then word starts, then anywhere), each group in the chosen
/// sort order.
pub fn filter_sort(
    index: &LibraryIndex,
    query: &str,
    sort: SortCol,
    ascending: bool,
) -> Vec<usize> {
    let q = Query::new(query);
    let rows: Vec<(u8, usize)> = index
        .songs
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            if q.is_empty() {
                Some((1, i))
            } else {
                q.score(&s.search_key, s.number).map(|score| (score, i))
            }
        })
        .collect();
    // Sort keys come pre-folded from the library thread; only the Format
    // and Folder columns build one, and only for the songs that matched.
    use std::borrow::Cow;
    fn sort_key(s: &Song, sort: SortCol) -> (Cow<'_, str>, Cow<'_, str>, u32) {
        let b = Cow::Borrowed;
        match sort {
            SortCol::Number => (b(""), b(""), s.number),
            SortCol::Artist | SortCol::Sung => (b(&s.sort_artist), b(&s.sort_title), s.number),
            SortCol::Title => (b(&s.sort_title), b(&s.sort_artist), s.number),
            SortCol::Format => (Cow::Owned(s.files.label()), b(&s.sort_artist), s.number),
            SortCol::Folder => (
                Cow::Owned(s.folder_label.to_lowercase()),
                b(&s.sort_artist),
                s.number,
            ),
        }
    }
    let mut keyed: Vec<_> = rows
        .iter()
        .map(|&(score, i)| (score, sort_key(&index.songs[i], sort), i))
        .collect();
    keyed.sort_by(|(sa, ka, _), (sb, kb, _)| {
        let ord = ka.cmp(kb);
        sa.cmp(sb).then(if ascending { ord } else { ord.reverse() })
    });
    keyed.into_iter().map(|(_, _, i)| i).collect()
}

/// The status line text.
pub fn status_text(index: &LibraryIndex, status: &Status, roots: usize) -> String {
    if roots == 0 {
        return "No library folders yet - add the folder that holds your karaoke files.".into();
    }
    let songs = index.songs.len();
    let mut parts = vec![format!(
        "{} song{}",
        songs,
        if songs == 1 { "" } else { "s" }
    )];
    if status.scanning {
        parts.push(format!(
            "{}… {} folders so far",
            if status.checking {
                "checking for changes"
            } else {
                "scanning"
            },
            status.folders_scanned
        ));
    } else if status.last_full_scan.is_some() {
        parts.push("up to date".into());
    }
    let unwatched = status
        .watch_errors
        .iter()
        .filter(|(_, e)| e.is_some())
        .count();
    if unwatched == 0 && !status.watch_errors.is_empty() {
        parts.push("watching for changes".into());
    } else if unwatched > 0 {
        parts.push(format!(
            "auto-update off for {unwatched} folder{} (rescanning every {} min)",
            if unwatched == 1 { "" } else { "s" },
            super::worker::PERIODIC_RESCAN.as_secs() / 60
        ));
    }
    if status.stopped {
        parts.push("library updates stopped - restart the app".into());
    }
    parts.join(" · ")
}

impl LibraryView {
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        index: &LibraryIndex,
        status: &Status,
        roots: &[SavedRoot],
        singers: &[(super::rotation::SingerId, String)],
        projects: &[super::to_editor::KnownProject],
        sung: &Sung,
    ) -> Vec<ViewAction> {
        let mut actions = Vec::new();
        if roots.is_empty() {
            ui.horizontal(|ui| {
                ui.label("No karaoke folder yet.");
                if ui.button("📁 Add your karaoke folder…").clicked() {
                    actions.push(ViewAction::OpenSettings);
                }
            });
        }
        self.preview_section(ui, index, roots, status, &mut actions);

        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(status_text(index, status, roots.len())).weak());
            if let Some(err) = &status.error {
                ui.colored_label(egui::Color32::from_rgb(230, 160, 60), format!("⚠ {err}"))
                    .on_hover_text("The library thread hit a problem and restarted itself.");
            }
        });
        if !index.skipped.is_empty() {
            egui::CollapsingHeader::new(format!("⚠ {} item(s) skipped", index.skipped.len()))
                .id_salt("host_skipped")
                .show(ui, |ui| {
                    for s in index.skipped.iter().take(200) {
                        ui.label(format!("{} - {}", s.path.display(), s.reason));
                    }
                });
        }
        ui.separator();

        ui.horizontal(|ui| {
            ui.label("🔍");
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("Search artist, title, disc ID or song number")
                    .desired_width(360.0),
            );
            if r.changed() {
                self.cache_key = None;
            }
            if !self.query.is_empty() && ui.small_button("✖").clicked() {
                self.query.clear();
            }
            if self.dup_count.0 != index.generation {
                self.dup_count = (
                    index.generation,
                    index.songs.iter().filter(|s| s.copies > 1).count(),
                );
            }
            if self.dup_count.1 > 0 || self.dups_only {
                ui.checkbox(
                    &mut self.dups_only,
                    format!("Duplicates ({})", self.dup_count.1),
                )
                .on_hover_text(
                    "Songs that are in the library more than once (the same artist and \
                         title). Guests see each song once, in the songbook and on phones: a \
                         copy that plays, a video before a zip before a CDG.",
                );
            }
            if sung.songs > 0 || self.popular.is_some() {
                let mut on = self.popular.is_some();
                let r = ui
                    .toggle_value(&mut on, format!("🔥 Popular here ({})", sung.songs))
                    .on_hover_text(
                        "Only songs that have been sung here, on any night, the most sung \
                         first. Counted from tonight and your past nights' recaps.",
                    );
                if r.changed() {
                    if let Some(before) = self.popular.take() {
                        (self.sort, self.ascending) = before;
                    } else {
                        self.popular = Some((self.sort, self.ascending));
                        (self.sort, self.ascending) = (SortCol::Sung, false);
                    }
                }
            }
            ui.separator();
            if ui
                .button("📚 Songbook…")
                .on_hover_text("The whole library as a PDF to print, or a web page for a tablet.")
                .clicked()
            {
                actions.push(ViewAction::Songbook);
            }
        });

        let key = (
            index.generation,
            self.query.clone(),
            self.sort,
            self.ascending,
            self.dups_only,
            self.popular.is_some(),
            sung.version,
        );
        if self.cache_key.as_ref() != Some(&key) {
            let by_sung = self.sort == SortCol::Sung;
            self.rows = filter_sort(index, &self.query, self.sort, self.ascending || by_sung);
            if self.popular.is_some() {
                self.rows.retain(|&i| sung.get(i).times > 0);
            }
            if by_sung && self.ascending {
                self.rows.sort_by_key(|&i| sung.get(i));
            } else if by_sung {
                self.rows.sort_by_key(|&i| std::cmp::Reverse(sung.get(i)));
            }
            if self.dups_only {
                self.rows.retain(|&i| index.songs[i].copies > 1);
            }
            self.cache_key = Some(key);
        }
        ui.label(
            egui::RichText::new(format!(
                "{} of {} songs",
                self.rows.len(),
                index.songs.len()
            ))
            .small()
            .weak(),
        );
        self.table(ui, index, singers, projects, sung, &mut actions);
        self.edit_dialog(ui.ctx(), &mut actions);
        actions
    }

    /// The library folders list, for the Library tab of the Host settings
    /// window.
    pub fn folders_ui(
        &mut self,
        ui: &mut egui::Ui,
        roots: &[SavedRoot],
        status: &Status,
        actions: &mut Vec<ViewAction>,
    ) {
        for (i, root) in roots.iter().enumerate() {
            ui.horizontal(|ui| {
                let watch = status
                    .watch_errors
                    .iter()
                    .find(|(p, _)| *p == root.path)
                    .and_then(|(_, e)| e.clone());
                let mins = super::worker::PERIODIC_RESCAN.as_secs() / 60;
                match watch {
                    Some(e) => ui.label("⏸").on_hover_text(format!(
                        "Not watching this folder for changes ({e}). It's still rescanned every {mins} minutes."
                    )),
                    None if status.network.contains(&root.path) => ui.label("🌐").on_hover_text(format!(
                        "Network folder. Changes made from this computer show up within a second; \
                         changes made from another computer or on the NAS itself show up within {mins} minutes."
                    )),
                    None => ui.label("👁").on_hover_text("Watching this folder: changes show up within a second."),
                };
                ui.label(root.path.display().to_string());
                let mut order = root.order;
                egui::ComboBox::from_id_salt(("host_root_order", i))
                    .selected_text(order.label())
                    .show_ui(ui, |ui| {
                        for o in [NameOrder::ArtistTitle, NameOrder::TitleArtist, NameOrder::Auto] {
                            ui.selectable_value(&mut order, o, o.label());
                        }
                    });
                if order != root.order {
                    actions.push(ViewAction::SetOrder(i, order));
                }
                if ui.small_button("Remove").on_hover_text("Stop using this folder. Your files aren't touched.").clicked() {
                    actions.push(ViewAction::RemoveRoot(i));
                }
            });
        }
        ui.horizontal(|ui| {
            if ui.button("➕ Add folder…").clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Choose a karaoke library folder")
                    .pick_folder()
                {
                    actions.push(ViewAction::AddRoot(path));
                }
            }
            if !roots.is_empty()
                && ui
                    .button("🔄 Rescan now")
                    .on_hover_text(
                        "Read every folder again, files and all. Normally only folders that \
                         changed are read again; this also catches a song file replaced by \
                         one with the same name (done by itself every hour).",
                    )
                    .clicked()
            {
                actions.push(ViewAction::RescanAll);
            }
        });
        ui.label(
            egui::RichText::new(
                "Subfolders are included (one folder per artist is fine). Songs are read from \
                 file names like \"Artist - Title\".",
            )
            .small()
            .weak(),
        );
    }

    /// After a new folder's first scan: show a few parsed names and ask if
    /// the order is right.
    fn preview_section(
        &mut self,
        ui: &mut egui::Ui,
        index: &LibraryIndex,
        roots: &[SavedRoot],
        status: &Status,
        actions: &mut Vec<ViewAction>,
    ) {
        if status.scanning {
            return;
        }
        let Some((i, root)) = roots.iter().enumerate().find(|(_, r)| !r.confirmed) else {
            return;
        };
        let sample: Vec<&Song> = index
            .songs
            .iter()
            .filter(|s| s.root == i && !s.artist.is_empty())
            .step_by((index.songs.len() / 5).max(1))
            .take(5)
            .collect();
        if sample.is_empty() {
            return;
        }
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.strong(format!(
                "Check how song names were read in {}",
                root.path.display()
            ));
            egui::Grid::new(("host_preview", i))
                .striped(true)
                .show(ui, |ui| {
                    ui.label(egui::RichText::new("Artist").weak());
                    ui.label(egui::RichText::new("Title").weak());
                    ui.end_row();
                    for s in &sample {
                        ui.label(&s.artist);
                        ui.label(&s.title);
                        ui.end_row();
                    }
                });
            ui.horizontal(|ui| {
                if ui.button("✔ Looks right").clicked() {
                    actions.push(ViewAction::ConfirmRoot(i));
                }
                let swapped = match root.order {
                    NameOrder::TitleArtist => NameOrder::ArtistTitle,
                    _ => NameOrder::TitleArtist,
                };
                if ui
                    .button("↔ Swap - artist and title are the other way round")
                    .clicked()
                {
                    actions.push(ViewAction::SetOrder(i, swapped));
                    actions.push(ViewAction::ConfirmRoot(i));
                }
                if root.order != NameOrder::Auto
                    && ui
                        .button("Guess per folder (Auto)")
                        .on_hover_text("For libraries that mix both orders.")
                        .clicked()
                {
                    actions.push(ViewAction::SetOrder(i, NameOrder::Auto));
                }
            });
        });
    }

    fn table(
        &mut self,
        ui: &mut egui::Ui,
        index: &LibraryIndex,
        singers: &[(super::rotation::SingerId, String)],
        projects: &[super::to_editor::KnownProject],
        sung: &Sung,
        actions: &mut Vec<ViewAction>,
    ) {
        let row_h = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
        let mut clicked_sort = None;
        TableBuilder::new(ui)
            .id_salt("host_library_table")
            .striped(true)
            .resizable(true)
            .sense(egui::Sense::click_and_drag())
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::exact(56.0))
            .column(Column::initial(220.0).at_least(80.0).clip(true))
            .column(Column::initial(300.0).at_least(80.0).clip(true))
            .column(Column::exact(56.0))
            .column(Column::initial(110.0).at_least(60.0).clip(true))
            .column(Column::remainder().at_least(80.0).clip(true))
            .header(row_h, |mut header| {
                for (col, name) in [
                    (SortCol::Number, "#"),
                    (SortCol::Artist, "Artist"),
                    (SortCol::Title, "Title"),
                    (SortCol::Sung, "Sung"),
                    (SortCol::Format, "Format"),
                    (SortCol::Folder, "Folder"),
                ] {
                    header.col(|ui| {
                        let arrow = if self.sort == col {
                            if self.ascending {
                                " ⏶"
                            } else {
                                " ⏷"
                            }
                        } else {
                            ""
                        };
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(format!("{name}{arrow}")).strong(),
                                )
                                .frame(false),
                            )
                            .clicked()
                        {
                            clicked_sort = Some(col);
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(row_h, self.rows.len(), |mut row| {
                    let row_index = row.index();
                    let song = &index.songs[self.rows[row_index]];
                    let weak = !song.files.playable();
                    // Not selectable: selectable text takes clicks, so
                    // right-clicking a song's name wouldn't open its menu.
                    let cell = |ui: &mut egui::Ui, t: &str| {
                        let r = egui::RichText::new(t);
                        let r = if weak { r.weak() } else { r };
                        ui.add(egui::Label::new(r).selectable(false));
                    };
                    row.col(|ui| cell(ui, &song.number.to_string()));
                    row.col(|ui| {
                        cell(ui, &song.artist);
                        if song.overridden {
                            ui.add(
                                egui::Label::new(egui::RichText::new("✏").small().weak())
                                    .selectable(false),
                            )
                            .on_hover_text("Name fixed by hand");
                        }
                    });
                    row.col(|ui| {
                        cell(ui, &song.title);
                        if song.copies > 1 {
                            let hover = match song.copy_of {
                                None => format!(
                                    "In the library {} times. This is the copy guests see \
                                     in the songbook and on phones.",
                                    song.copies
                                ),
                                Some(n) => format!(
                                    "In the library {} times. Guests see song {n} instead \
                                     of this copy.",
                                    song.copies
                                ),
                            };
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(format!("×{}", song.copies))
                                        .small()
                                        .weak(),
                                )
                                .selectable(false),
                            )
                            .on_hover_text(hover);
                        }
                    });
                    row.col(|ui| {
                        let count = sung.get(self.rows[row_index]);
                        if count.times > 0 {
                            let text = egui::RichText::new(count.times.to_string());
                            ui.add(egui::Label::new(text).selectable(false))
                                .on_hover_text(count.text());
                        }
                    });
                    row.col(|ui| cell(ui, &song.files.label()));
                    row.col(|ui| cell(ui, &song.folder_label));
                    let r = row.response();
                    if song.files.playable() {
                        // Drag a song onto a singer in the rotation panel.
                        r.dnd_set_drag_payload(super::night::DraggedSong(song.id.clone()));
                    }
                    r.context_menu(|ui| {
                        if song.files.playable() {
                            queue_menu(ui, song, singers, actions);
                            ui.separator();
                        }
                        song_menu(ui, song, &mut self.editing, projects, actions);
                    });
                });
            });
        if let Some(col) = clicked_sort {
            if self.sort == col {
                self.ascending = !self.ascending;
            } else {
                self.sort = col;
                // The most sung first.
                self.ascending = col != SortCol::Sung;
            }
        }
    }

    fn edit_dialog(&mut self, ctx: &egui::Context, actions: &mut Vec<ViewAction>) {
        let Some(edit) = &mut self.editing else {
            return;
        };
        let mut close = false;
        egui::Window::new("Fix song name")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                // Fixed sizes: in a grid inside a fixed-size window, text
                // boxes otherwise stay as narrow as their first frame.
                egui::Grid::new("host_edit_grid").show(ui, |ui| {
                    ui.label("Artist");
                    ui.add_sized([340.0, 22.0], egui::TextEdit::singleline(&mut edit.artist));
                    ui.end_row();
                    ui.label("Title");
                    ui.add_sized([340.0, 22.0], egui::TextEdit::singleline(&mut edit.title));
                    ui.end_row();
                });
                ui.label(
                    egui::RichText::new("Only changes how it's listed - the file isn't renamed.")
                        .small()
                        .weak(),
                );
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        actions.push(ViewAction::SetNameOverride(
                            edit.id.clone(),
                            Some(NameOverride {
                                artist: edit.artist.trim().to_string(),
                                title: edit.title.trim().to_string(),
                            }),
                        ));
                        close = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                });
            });
        if close {
            self.editing = None;
        }
    }
}

fn queue_menu(
    ui: &mut egui::Ui,
    song: &Song,
    singers: &[(super::rotation::SingerId, String)],
    actions: &mut Vec<ViewAction>,
) {
    ui.menu_button("🎤 Queue for…", |ui| {
        for (id, name) in singers {
            if ui.button(name).clicked() {
                actions.push(ViewAction::QueueFor(song.id.clone(), *id));
                ui.close();
            }
        }
        if !singers.is_empty() {
            ui.separator();
        }
        if ui.button("➕ New singer…").clicked() {
            actions.push(ViewAction::QueueForNew(song.id.clone()));
            ui.close();
        }
    });
}

fn song_menu(
    ui: &mut egui::Ui,
    song: &Song,
    editing: &mut Option<EditDialog>,
    projects: &[super::to_editor::KnownProject],
    actions: &mut Vec<ViewAction>,
) {
    use super::to_editor::{source_for, EditorSource, NOTHING_TO_OPEN};
    let source = source_for(song, projects);
    let hover = match &source {
        Some(EditorSource::Project(p)) => format!(
            "Opens its project, {}, in the editor, to fix the timing and export it again. \
             Host mode keeps running: click Host to come back.",
            p.display()
        ),
        Some(EditorSource::Cdg { .. }) => "No project was found for this song, so this \
             starts one with its audio. Paste the lyrics, then \"Import timing from this \
             song's .cdg\" copies its timing onto them. Host mode keeps running: click Host to \
             come back."
            .to_string(),
        Some(EditorSource::Lyrics { .. }) => "No project was found for this song, so this \
             starts one with its audio and its lyrics file, timing included. Host mode keeps \
             running: click Host to come back."
            .to_string(),
        None => String::new(),
    };
    let r = ui
        .add_enabled(source.is_some(), egui::Button::new("🎬 Open in the editor"))
        .on_hover_text(hover)
        .on_disabled_hover_text(NOTHING_TO_OPEN);
    if r.clicked() {
        if let Some(s) = source {
            actions.push(ViewAction::OpenInEditor(s));
        }
        ui.close();
    }
    ui.separator();
    if ui.button("✏ Fix artist / title…").clicked() {
        *editing = Some(EditDialog {
            id: song.id.clone(),
            artist: song.artist.clone(),
            title: song.title.clone(),
        });
        ui.close();
    }
    if ui.button("↔ Swap artist and title").clicked() {
        actions.push(ViewAction::SetNameOverride(
            song.id.clone(),
            Some(NameOverride {
                artist: song.title.clone(),
                title: song.artist.clone(),
            }),
        ));
        ui.close();
    }
    let folder = if song.folder_label.is_empty() {
        "the library folder".to_string()
    } else {
        format!("\"{}\"", song.folder_label)
    };
    let swap_label = if song.folder_swapped {
        format!("↔ Undo swap for everything in {folder}")
    } else {
        format!("↔ Swap artist and title for everything in {folder}")
    };
    if ui.button(swap_label).clicked() {
        actions.push(ViewAction::SetFolderSwap(
            song.folder.clone(),
            !song.folder_swapped,
        ));
        ui.close();
    }
    if song.overridden && ui.button("↺ Back to the name from the file").clicked() {
        actions.push(ViewAction::SetNameOverride(song.id.clone(), None));
        ui.close();
    }
    ui.separator();
    if let Some(p) = song.files.primary() {
        if ui.button("📋 Copy file path").clicked() {
            ui.ctx().copy_text(p.display().to_string());
            ui.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::library::SongFiles;

    fn song(number: u32, artist: &str, title: &str) -> Song {
        Song {
            number,
            artist: artist.into(),
            title: title.into(),
            disc_id: None,
            files: SongFiles {
                video: Some(format!("/l/{artist} - {title}.mp4").into()),
                ..Default::default()
            },
            id: format!("/l/{number}").into(),
            folder: "/l".into(),
            folder_label: String::new(),
            root: 0,
            overridden: false,
            folder_swapped: false,
            search_key: super::super::search::song_key(artist, title, None),
            sort_artist: super::super::search::normalize(artist),
            sort_title: super::super::search::normalize(title),
            copies: 1,
            copy_of: None,
        }
    }

    fn index() -> LibraryIndex {
        LibraryIndex {
            songs: vec![
                song(3, "Toto", "Africa"),
                song(1, "ABBA", "Waterloo"),
                song(2, "Queen", "Bohemian Rhapsody"),
                song(4, "Queen", "Another One Bites the Dust"),
            ],
            skipped: vec![],
            generation: 1,
        }
    }

    fn titles(ix: &LibraryIndex, rows: &[usize]) -> Vec<String> {
        rows.iter().map(|&i| ix.songs[i].title.clone()).collect()
    }

    #[test]
    fn sorts_by_each_column_both_ways() {
        let ix = index();
        let r = filter_sort(&ix, "", SortCol::Artist, true);
        assert_eq!(
            titles(&ix, &r),
            vec![
                "Waterloo",
                "Another One Bites the Dust",
                "Bohemian Rhapsody",
                "Africa"
            ]
        );
        let r = filter_sort(&ix, "", SortCol::Number, false);
        assert_eq!(
            titles(&ix, &r),
            vec![
                "Another One Bites the Dust",
                "Africa",
                "Bohemian Rhapsody",
                "Waterloo"
            ]
        );
        let r = filter_sort(&ix, "", SortCol::Title, true);
        assert_eq!(titles(&ix, &r)[0], "Africa");
    }

    #[test]
    fn search_filters_and_ranks() {
        let ix = index();
        assert_eq!(
            titles(&ix, &filter_sort(&ix, "queen", SortCol::Artist, true)).len(),
            2
        );
        // Song number match comes first.
        let r = filter_sort(&ix, "3", SortCol::Artist, true);
        assert_eq!(titles(&ix, &r), vec!["Africa"]);
        // Word-start matches rank above mid-word matches.
        let r = filter_sort(&ix, "a", SortCol::Artist, true);
        assert_eq!(ix.songs[r[0]].artist, "ABBA");
        assert!(filter_sort(&ix, "nothing like this", SortCol::Artist, true).is_empty());
    }

    /// Right-clicking right on a song's text (not just the empty part of
    /// the row) must open its menu. It didn't: the labels were selectable
    /// text, which took the click before the row saw it.
    #[test]
    fn right_click_on_a_song_name_opens_its_menu() {
        let ix = index();
        let st = Status::default();
        let ctx = egui::Context::default();
        let mut view = LibraryView::default();
        let mut frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 800.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let _ = view.show(ui, &ix, &st, &[], &[], &[], &Default::default());
            });
            out.textures_delta.clear();
            out
        };
        let out = frame(vec![]);
        let title_pos = out
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text() == "Africa" => Some(t.pos),
                _ => None,
            })
            .expect("the table shows the song");
        let at = title_pos + egui::vec2(6.0, 6.0);
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Default::default(),
        };
        frame(vec![egui::Event::PointerMoved(at)]);
        frame(vec![button(true)]);
        frame(vec![button(false)]);
        frame(vec![]);
        assert!(
            egui::Popup::is_any_open(&ctx),
            "no menu after right-clicking the title text"
        );
    }

    #[test]
    fn status_line() {
        let ix = index();
        let mut st = Status::default();
        assert!(status_text(&ix, &st, 0).starts_with("No library folders"));
        st.scanning = true;
        st.folders_scanned = 12;
        assert_eq!(
            status_text(&ix, &st, 1),
            "4 songs · scanning… 12 folders so far"
        );
        st.scanning = false;
        st.last_full_scan = Some(std::time::SystemTime::now());
        st.watch_errors = vec![("/l".into(), None)];
        assert_eq!(
            status_text(&ix, &st, 1),
            "4 songs · up to date · watching for changes"
        );
        st.watch_errors = vec![("/l".into(), Some("limit".into()))];
        assert!(status_text(&ix, &st, 1).contains("auto-update off for 1 folder"));
    }
}
