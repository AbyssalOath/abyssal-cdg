//! Running the night: the singer rotation ([`Show`]), the [`Player`] and
//! the singer screen, plus the operator's controls for them (the transport
//! bar and the rotation panel).
//!
//! [`Night::background`] runs every frame while Host mode is on - even
//! while the operator is in the editor - so a song never stops because
//! someone clicked "Create".

use super::display;
use super::library::SongFiles;
use super::mediactl::OtherApps;
use super::music::{MusicLibrary, Shuffle};
use super::people::{Again, Finder, Known, People, Person};
use super::people_ui::{about, adjust_text, again_list, name_box, PeopleWindow, Suggestions};
use super::phones::{Phones, Rules};
use super::player::{self, Player, PlayerEvent};
use super::popular::{self, Sung};
use super::reactions::Tally;
use super::recap::{self, Recap};
use super::rotation::{
    Celebrate, EntryId, JoinAt, NewcomerSlot, Show, ShowError, SingerId, SongRef, Style,
};
use super::screen_window::{OwnedCodes, ScreenShare, ScreenView};
use super::settings::{MusicPrefs, MusicSource, PhonePrefs, PlayerPrefs, MAX_MUSIC_VOLUME};
use super::shortcuts::{self, Shortcut, Shortcuts};
use super::showfile;
use super::tap_test::{Outcome, TapTest, TAPS};
use super::ui::{filter_sort, SortCol};
use super::worker::{LibraryIndex, Song};
use egui::{Color32, RichText};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SCREEN_ID: &str = "host_singer_screen";

/// A change picked in a menu, applied after drawing (the menu borrows
/// the show while it's drawn).
type Deferred = Box<dyn FnOnce(&mut Night)>;

/// A song dragged from the library onto a singer.
#[derive(Clone, Debug)]
pub struct DraggedSong(pub PathBuf);

pub fn song_ref(s: &Song) -> SongRef {
    SongRef {
        id: s.id.clone(),
        number: s.number,
        artist: s.artist.clone(),
        title: s.title.clone(),
    }
}

fn find_song<'a>(index: &'a LibraryIndex, id: &Path) -> Option<&'a Song> {
    index.songs.iter().find(|s| s.id == id)
}

/// CD+G plays 300 packets of 24 bytes a second.
const CDG_BYTES_PER_SEC: u64 = 300 * 24;

pub fn fmt_time(t: f64) -> String {
    let t = t.max(0.0) as u64;
    format!("{}:{:02}", t / 60, t % 60)
}

/// How many songs the phones' Popular here and Sing it again list.
const MAX_POPULAR_HERE: usize = 20;
const MAX_AGAIN: usize = 50;

#[derive(Default)]
struct QuickAdd {
    singer: String,
    names: Suggestions,
    song: String,
    /// Where the songs they sang before are listed, while they are.
    again: Option<egui::Rect>,
    /// (generation, query) the results were found for.
    key: Option<(u64, String)>,
    results: Vec<usize>,
}

/// What singers sang before, worked out once for each until something
/// changes.
#[derive(Default)]
struct AgainCache {
    /// The library, the show, its last song's end and the people then.
    key: (u64, u64, u64, u64),
    lists: HashMap<String, Arc<Vec<Again>>>,
    /// Everyone who sang on another night, in small letters.
    earlier: Option<Arc<HashSet<String>>>,
    /// Everyone who sang, tonight included.
    people: Option<Vec<Person>>,
}

struct RenameDialog {
    singer: SingerId,
    name: String,
}

/// "Queue for a new singer": the song waiting for a name.
struct NewSingerDialog {
    song: SongRef,
    name: String,
    names: Suggestions,
    /// The name box has been given the keyboard (once: grabbing it every
    /// frame would stop Enter from ever registering).
    focused: bool,
}

pub struct Night {
    data_dir: Option<PathBuf>,
    pub show: Show,
    saved: Option<Show>,
    save_error: Option<String>,
    pub player: Player,
    pub(super) prefs: PlayerPrefs,
    /// What the singer screen shows, shared with its own window.
    screen: ScreenShare,
    /// The library (its generation) the open song requests were last
    /// matched against.
    asks_matched: Option<u64>,
    /// Start the next singer at this time (auto-advance).
    countdown: Option<Instant>,
    /// Songs' lengths as they played (seconds), and `.cdg` songs' from
    /// their size, for the phones' Line-up.
    played_secs: HashMap<PathBuf, u32>,
    /// What the host turned songs up or down, and the number of the song
    /// playing, to keep it under.
    volumes: super::loudness::SongVolumes,
    song_number: Option<u32>,
    /// How wide the player's controls are in one row (see `controls`).
    controls_width: f32,
    cdg_secs: HashMap<PathBuf, Option<u32>>,
    /// The operator is holding whoever is up next (`Some(entry)`, or
    /// `Some(None)` when nobody is): they pressed Wait, stopped a song, a
    /// song couldn't play, or the app just opened. Auto-advance doesn't
    /// start a countdown by itself until a song starts or someone else is
    /// up next (such as the first singer to join an empty night).
    hold: Option<Option<EntryId>>,
    /// The entry preloaded (so it isn't looked up every frame).
    preloaded_for: Option<EntryId>,
    /// The song the player was last asked to play (it may still be
    /// loading).
    playing: Option<PathBuf>,
    screen_open: bool,
    /// The audience screen (see `audience.rs`): what it shows, its window,
    /// its picture, and when what it shows was last worked out.
    pub(super) audience: super::audience::AudienceShare,
    pub(super) audience_win: super::audience::AudienceWindow,
    pub(super) audience_backdrop: super::look::Backdrop,
    /// The sound board: its settings, the sounds ready to play (by what
    /// they play), and its window.
    pub board: super::soundboard::BoardPrefs,
    board_clips: HashMap<super::soundboard::PadSound, super::soundboard::Clip>,
    pub(super) board_win: super::soundboard_ui::BoardWindow,
    /// Recording each song (see `recorder.rs`), its settings tab, the
    /// last problem told (not told again until it changes), tonight's
    /// folder name, and the last take finished.
    pub(super) recorder: super::recorder::Recorder,
    pub(super) rec_ui: super::recording_ui::RecordingUi,
    pub(super) rec_error: Option<String>,
    rec_night: Option<String>,
    pub(super) rec_last: Option<PathBuf>,
    /// The song a take couldn't start for (not tried again).
    rec_failed: Option<u64>,
    audience_at: Option<Instant>,
    fullscreen: bool,
    /// When `fullscreen` was last changed from here.
    fullscreen_set: Option<Instant>,
    /// Where the singer screen opened (the remembered spot, fixed for as
    /// long as it's open: the window builder must not change while the
    /// window is being dragged).
    screen_opened_at: Option<Option<[f32; 2]>>,
    /// The last thing worth telling the operator (an error, a warning).
    pub message: Option<(String, bool)>,
    quick: QuickAdd,
    rename: Option<RenameDialog>,
    new_singer: Option<NewSingerDialog>,
    expanded: Option<SingerId>,
    /// Sound devices found when the menu was first opened.
    devices: Option<Vec<String>>,
    confirm_new_night: bool,
    /// The cheers for the current song (or the one on `card`).
    tally: Tally,
    /// The song those are for (its `started`).
    tally_for: Option<u64>,
    /// The kept recaps of past nights changed (or should be read again).
    pub nights_changed: bool,
    /// Singers remembered between nights.
    pub people: People,
    people_win: PeopleWindow,
    again: AgainCache,
    /// The nights that are over, read when needed.
    past: Option<Vec<Recap>>,
    /// How often each song was sung, and what that was worked out for:
    /// the library, how many songs were sung, when the last ended, and
    /// whether that's tonight.
    sung: ((u64, usize, u64, bool), Arc<Sung>),
    /// For [`Night::sang_before`], and the library it's from.
    finder: (Option<u64>, Finder),
    /// The phones' Popular here, and the counts and library it's from.
    top: ((u64, u64), Vec<u32>),
    /// Whose "Sing it again" menu is open.
    again_menu: Option<SingerId>,
    /// The crowd's card, for a few seconds after a song.
    card: Option<CheerCard>,
    /// Picking someone at random: the spin on the singer screen (see
    /// `wheel.rs`), until the host closes it.
    pick: Option<PickRun>,
    /// N was pressed during this song, and when: again soon after means
    /// the next singer (see [`Self::shortcut`]).
    skip_asked: Option<(EntryId, Instant)>,
    keys: Shortcuts,
    pub loud_report: super::loud_report::LoudReport,
    /// The tap-along test for the screen delay, and when it was last on
    /// screen (it stops when its settings tab is closed).
    tap_test: Option<(TapTest, Instant)>,
    /// Where the operator is dragging the song position bar to.
    scrub: Option<f64>,
    pub music_prefs: MusicPrefs,
    music_lib: Option<MusicLibrary>,
    shuffle: Shuffle,
    /// The track after the one playing, dealt early to measure it.
    next_track: Option<PathBuf>,
    /// The music's fade level now (0-1) and where it's heading.
    music_gain: f32,
    music_target: f32,
    /// Since when nothing karaoke has been playing.
    idle_since: Instant,
    last_tick: Instant,
    /// The operator skipped the track: next one once this has faded.
    music_skip: bool,
    /// A karaoke song waiting for the music to fade out first.
    deferred: Option<(PathBuf, SongFiles)>,
    /// The host's own music app, when that's the music source.
    other: Option<OtherApps>,
    /// Waiting for the other app to fade out and pause: the request's
    /// number and when it was made.
    other_quieting: Option<(u64, Instant)>,
    /// The other app was paused for a song and should play again once
    /// nobody's up.
    other_to_resume: bool,
    /// Song requests from phones (the room, its guests, the relay link).
    pub phones: Phones,
    pub phone_prefs: PhonePrefs,
    /// The singer screen's own look while nobody's up.
    pub look: super::look::ScreenPrefs,
    pub(super) backdrop: super::look::Backdrop,
    pub(super) look_tab: super::look::LookTab,
    pub(super) collage: super::collage::Collage,
    /// Songs guests asked for that aren't in the library (📝 Requests).
    pub asks: super::asks::AskBook,
    /// The request page's QR code (its link, and the texture).
    ask_qr: Option<(String, egui::TextureHandle)>,
    /// The host's tip page as a QR code (see `ask_qr`).
    tip_qr: Option<(String, egui::TextureHandle)>,
    /// The host's note of tips, and its window.
    pub(super) tips: super::tips::TipLog,
    pub(super) tips_win: super::tips_ui::TipsWindow,
    /// The room's QR code (for the link it was made from).
    qr: Option<(String, egui::TextureHandle)>,
    /// The optional "join the Wi-Fi" code, made when its text changes.
    wifi_qr: Option<(String, egui::TextureHandle)>,
    phones_repaint_set: bool,
    /// Guests' photos as textures, by photo stamp (made once per photo).
    photo_tex: HashMap<u64, egui::TextureHandle>,
    /// The photos of whoever is up next (two for a duet), for the singer
    /// screen.
    up_next_photos: Vec<egui::TextureHandle>,
}

/// Fade steps never jump more than this per frame (a stalled frame
/// shouldn't cut the music dead).
const MAX_FADE_STEP: f32 = 0.25;

/// How many songs are on the reel. (All of a big library's would only go
/// past in a blur.)
const REEL_SONGS: usize = 24;

/// A song as the reel shows it.
fn song_name(s: &Song) -> String {
    match s.artist.trim() {
        "" => s.title.clone(),
        artist => format!("{} - {artist}", s.title),
    }
}

/// A spin on the singer screen.
struct PickRun {
    spin: super::wheel::Spin,
    heading: String,
    /// Picked before this spin, shown under it.
    picked: Vec<String>,
    /// What it says once it stops (empty: the winner's name).
    result: String,
    started: Instant,
    /// Its ticks are playing (the picture follows their clock); without
    /// sound, it follows the wall clock.
    sound: bool,
}

/// Who the crowd's card is for.
struct CheerCard {
    /// Both, for a duet.
    singers: Vec<SingerId>,
    name: String,
    song: String,
    until: Instant,
}

/// How long the crowd's card stays up. Guests can still cheer meanwhile:
/// that's when people clap.
const CARD_SECS: u32 = 8;

/// How long the "Singing now" and "Up next" labels stay on a song whose
/// picture fills the screen: gone before most songs' first words.
const LABELS_SECS: f64 = 8.0;

/// How long N waits to be pressed again before it skips someone's song.
const SKIP_WAIT: Duration = Duration::from_secs(3);

/// What "My music app" can do on this system.
#[cfg(target_os = "macos")]
const OTHER_APP_NOTE: &str = "Works with the Spotify app and Apple Music, not a browser tab: for \
     Spotify, use its Mac app. macOS asks once whether Abyssal may control them - choose Allow.";
#[cfg(windows)]
const OTHER_APP_NOTE: &str = "Works with any app that shows in Windows' media controls (Spotify, \
     browsers, Apple Music, VLC...).";
#[cfg(not(any(target_os = "macos", windows)))]
const OTHER_APP_NOTE: &str = "Works with any player that shows in your desktop's media controls \
     (Spotify, browsers, Rhythmbox, VLC, mpv with mpris...).";

/// No music app is running, as far as we can tell.
const NO_APP_NOTE: &str = if cfg!(target_os = "macos") {
    "No music app found. Open the Spotify app or Apple Music (a browser tab doesn't work on a Mac)."
} else {
    "No music app found yet. Open your music app and press play."
};

/// Going in or out of fullscreen takes a moment (a Mac animates it). What
/// the window says about it until then is old news.
const FULLSCREEN_SETTLES: Duration = Duration::from_secs(2);

/// Whether the singer screen is fullscreen: what we `asked` for (at `set`),
/// unless the window has since said otherwise.
pub(super) fn really_full(
    asked: bool,
    set: Option<Instant>,
    window: Option<(bool, Instant)>,
) -> bool {
    match window {
        Some((full, at))
            if set.is_none_or(|s| at.saturating_duration_since(s) > FULLSCREEN_SETTLES) =>
        {
            full
        }
        _ => asked,
    }
}

/// What volume leveling did to this `what` (a song or a track).
fn leveling_text(what: &str, db: f32) -> String {
    match db.round() as i32 {
        0 => format!("Volume leveling is on: this {what} needed no change."),
        l if l < 0 => format!(
            "Volume leveling is on: it turned this {what} down {} dB.",
            -l
        ),
        l => format!("Volume leveling is on: it turned this {what} up {l} dB."),
    }
}

impl Night {
    pub fn new(data_dir: Option<PathBuf>, prefs: PlayerPrefs, music_prefs: MusicPrefs) -> Night {
        let mut show = showfile::load(data_dir.as_deref());
        let phones = Phones::load(data_dir.as_deref(), "Karaoke");
        // The two files are saved separately: never let the show reuse a
        // singer ID a saved phone still points to.
        show.reserve_singer_ids(phones.logic.guests.max_singer_id());
        show.fill_in_adjusts();
        let people = People::load(data_dir.as_deref(), show.history().len());
        let up_next = show.next().map(|t| t.entry);
        let data_dir_for_asks = data_dir.clone();
        let tips = super::tips::TipLog::load(data_dir.as_deref());
        let mut player = Player::default();
        let screen = ScreenShare::new(player.feed());
        player.set_volume(prefs.volume);
        player.set_leveling(prefs.level_songs);
        player.set_softening(prefs.soften_peaks);
        player.set_video_height(prefs.video_height as usize);
        player.prefer_device(prefs.device.clone());
        player.set_screen_delay(prefs.screen_delay());
        player.set_mono(prefs.mono);
        player.set_tone(prefs.tone);
        player.set_music_device(prefs.music_device.clone());
        Night {
            data_dir,
            saved: Some(show.clone()),
            show,
            save_error: None,
            player,
            prefs,
            screen,
            asks_matched: None,
            countdown: None,
            played_secs: HashMap::new(),
            volumes: super::loudness::SongVolumes::load(data_dir_for_asks.as_deref()),
            song_number: None,
            controls_width: 0.0,
            cdg_secs: HashMap::new(),
            // Opening the app with people queued doesn't start a song by
            // itself: the operator starts the night.
            hold: Some(up_next),
            preloaded_for: None,
            playing: None,
            screen_open: false,
            audience: Default::default(),
            audience_win: Default::default(),
            audience_backdrop: Default::default(),
            board: Default::default(),
            board_clips: HashMap::new(),
            board_win: Default::default(),
            audience_at: None,
            recorder: Default::default(),
            rec_ui: Default::default(),
            rec_error: None,
            rec_night: None,
            rec_last: None,
            rec_failed: None,
            fullscreen: false,
            fullscreen_set: None,
            screen_opened_at: None,
            message: None,
            quick: QuickAdd::default(),
            rename: None,
            new_singer: None,
            expanded: None,
            devices: None,
            confirm_new_night: false,
            tally: Tally::default(),
            tally_for: None,
            nights_changed: false,
            people,
            people_win: PeopleWindow::default(),
            again: AgainCache::default(),
            past: None,
            sung: Default::default(),
            top: Default::default(),
            finder: Default::default(),
            again_menu: None,
            card: None,
            pick: None,
            skip_asked: None,
            keys: Shortcuts::default(),
            loud_report: Default::default(),
            tap_test: None,
            scrub: None,
            music_prefs,
            music_lib: None,
            shuffle: Shuffle::default(),
            next_track: None,
            music_gain: 0.0,
            music_target: 0.0,
            idle_since: Instant::now(),
            last_tick: Instant::now(),
            music_skip: false,
            deferred: None,
            other: None,
            other_quieting: None,
            other_to_resume: false,
            phones,
            phone_prefs: PhonePrefs::default(),
            look: Default::default(),
            backdrop: Default::default(),
            look_tab: Default::default(),
            collage: Default::default(),
            asks: super::asks::AskBook::load(data_dir_for_asks.as_deref()),
            ask_qr: None,
            tip_qr: None,
            tips,
            tips_win: Default::default(),
            qr: None,
            wifi_qr: None,
            photo_tex: HashMap::new(),
            up_next_photos: Vec::new(),
            phones_repaint_set: false,
        }
    }

    /// What the host lets phones do now.
    pub fn phone_rules(&self) -> Rules {
        Rules {
            approve_new: self.phone_prefs.approve_new,
            accepting: self.phone_prefs.accepting,
            asks: self.phone_prefs.asks,
            photos: self.phone_prefs.photos,
            lineup_songs: self.phone_prefs.lineup_songs,
            popular: self.phone_prefs.popular,
            duets: self.phone_prefs.duets,
            renames: self.phone_prefs.renames,
        }
    }

    /// The room's QR code, made when the link changes.
    pub fn qr_texture(&mut self, ctx: &egui::Context) -> Option<&egui::TextureHandle> {
        let link = self.phones.guest_link()?;
        if self.qr.as_ref().map(|(l, _)| l) != Some(&link) {
            let img = super::qr::image(&link)?;
            let tex = ctx.load_texture("host_room_qr", img, egui::TextureOptions::NEAREST);
            self.qr = Some((link, tex));
        }
        self.qr.as_ref().map(|(_, t)| t)
    }

    /// The "join the Wi-Fi" code, if the host set one up and the room is
    /// open.
    pub fn wifi_qr_texture(&mut self, ctx: &egui::Context) -> Option<&egui::TextureHandle> {
        let text = self
            .phone_prefs
            .wifi_code()
            .filter(|_| self.phones.is_open())?;
        if self.wifi_qr.as_ref().map(|(t, _)| t) != Some(&text) {
            let img = super::qr::image(&text)?;
            let tex = ctx.load_texture("host_wifi_qr", img, egui::TextureOptions::NEAREST);
            self.wifi_qr = Some((text, tex));
        }
        self.wifi_qr.as_ref().map(|(_, t)| t)
    }

    /// A photo as a texture (made once, then kept until there are many).
    pub fn photo_texture(
        &mut self,
        ctx: &egui::Context,
        photo: &super::photos::Photo,
    ) -> Option<egui::TextureHandle> {
        if let Some(t) = self.photo_tex.get(&photo.stamp) {
            return Some(t.clone());
        }
        if self.photo_tex.len() >= 400 {
            self.photo_tex.clear();
        }
        let tex = ctx.load_texture(
            format!("host_photo_{}", photo.stamp),
            photo.image()?,
            egui::TextureOptions::LINEAR,
        );
        self.photo_tex.insert(photo.stamp, tex.clone());
        Some(tex)
    }

    /// The photo of the guest whose phone is this singer, if photos are on.
    pub fn singer_photo(
        &mut self,
        ctx: &egui::Context,
        singer: SingerId,
    ) -> Option<egui::TextureHandle> {
        if !self.phone_prefs.photos {
            return None;
        }
        let p = self.phones.logic.photo_of_singer(singer)?.clone();
        self.photo_texture(ctx, &p)
    }

    /// Phone requests: handles what phones sent and sends what changed.
    fn phones_tick(&mut self, ctx: &egui::Context, index: &LibraryIndex) {
        if !self.phones_repaint_set {
            let ctx = ctx.clone();
            self.phones
                .set_repaint(Arc::new(move || ctx.request_repaint()));
            self.phones_repaint_set = true;
        }
        let rules = self.phone_rules();
        self.phones.update_lan(&self.phone_prefs.local_address);
        self.phones.logic.ask_link = self.phone_prefs.ask_link();
        self.phones.logic.tip = self
            .phone_prefs
            .tip_link()
            .filter(|_| self.phone_prefs.tip_on_phones)
            .map(|l| (l, self.phone_prefs.tip_caption()));
        if self.phones.is_open() {
            self.phones.logic.timing = self.line_timing(index);
            self.phones_know(index);
        }
        self.phones.logic.cheer_for = self.cheer_for();
        self.phones
            .set_remember_remote(self.phone_prefs.remember_remote);
        self.phones.tick(&mut self.show, index, rules);
        self.remote_tick(index);
        for r in self.phones.logic.take_renamed() {
            if let Some(p) = &r.person {
                self.people.rename(p, &r.to);
            }
            self.tell(format!("{} is called {} now.", r.from, r.to));
        }
        let cheers = self.phones.logic.take_cheers();
        if !cheers.is_empty() {
            for &r in &cheers {
                self.tally.add(r);
            }
            self.screen.state().floats.add(&cheers, Instant::now());
            ctx.request_repaint();
            if self.screen_open {
                ctx.request_repaint_of(egui::ViewportId::from_hash_of(SCREEN_ID));
            }
        }
        let now_s = unix_now();
        for a in self.phones.logic.take_asks() {
            let song = match (a.artist.is_empty(), a.title.is_empty()) {
                (false, false) => format!("{} - {}", a.artist, a.title),
                (true, _) => a.title.clone(),
                (_, true) => a.artist.clone(),
            };
            let who = a.from.clone().unwrap_or_else(|| "A guest".into());
            self.tell(format!("📝 {who} asked for {song} (see 📝 Requests)."));
            let id = self.asks.add(a.artist, a.title, a.note, a.from, now_s);
            self.phones.logic.note_ask(a.guest, id);
            self.asks_matched = None; // check the new one against the library
        }
        // Requests a song in the library now matches (one just added, or
        // a new request for a song that was there): the guest is told.
        if self.asks_matched != Some(index.generation) {
            self.asks_matched = Some(index.generation);
            for f in self.asks.match_library(index) {
                let told = self.phones.logic.ask_found(super::protocol::AddedSong {
                    ask: f.ask,
                    number: f.number,
                    artist: f.artist.clone(),
                    title: f.title.clone(),
                });
                let song = format!("{} - {}", f.artist, f.title);
                self.tell(if told {
                    format!("🎉 A requested song is in the library now: {song} (#{}). The guest who asked was told on their phone.", f.number)
                } else {
                    format!("🎉 A requested song is in the library now: {song} (#{}).", f.number)
                });
            }
        }
        self.asks.save_if_changed();
        self.up_next_photos = self
            .up_next_singers()
            .into_iter()
            .filter_map(|s| self.singer_photo(ctx, s))
            .collect();
        self.ask_qr_texture(ctx);
        self.tip_qr_texture(ctx);
        if self.phones.is_open() {
            // Keep answering phones while the window is in the background.
            ctx.request_repaint_after(Duration::from_millis(250));
            self.qr_texture(ctx);
            if self.wifi_qr_texture(ctx).is_none() {
                self.wifi_qr = None;
            }
        } else {
            self.qr = None;
            self.wifi_qr = None;
        }
    }

    /// What the phones need to know from earlier nights.
    fn phones_know(&mut self, index: &LibraryIndex) {
        self.phones.logic.earlier = self.earlier_names(index);
        self.phones.logic.popular_here = if self.phone_prefs.popular_here {
            let sung = self.sung(index);
            if self.top.0 != (sung.version, index.generation) {
                let top = sung.top(MAX_POPULAR_HERE, index);
                self.top = ((sung.version, index.generation), top);
            }
            self.top.1.clone()
        } else {
            Vec::new()
        };
        let guests = &self.phones.logic.guests.list;
        let who: Vec<_> = guests
            .iter()
            .filter_map(|g| Some((g.id, g.knows.clone()?)))
            .collect();
        let again = who.into_iter().map(|(gid, name)| {
            let mut seen = HashSet::new();
            let songs = self.sang_before(&name, index);
            let songs = songs
                .iter()
                .filter(|a| a.song.is_some() && seen.insert(a.listed))
                .take(MAX_AGAIN)
                .map(|a| (a.listed, a.adjust))
                .collect();
            (gid, songs)
        });
        self.phones.logic.again = again.collect();
    }

    /// About how long until each singer is up, in minutes: until their own
    /// first song, or for someone with none, the duet they're in. Empty
    /// when it's up to the host when the next song starts.
    fn waits(&mut self, index: &LibraryIndex) -> HashMap<SingerId, u32> {
        let timing = self.line_timing(index);
        let (mut own, mut duets) = (HashMap::new(), HashMap::new());
        for (t, at) in timing.starts(&self.show) {
            let Some(at) = at else { break };
            let mins = at.div_ceil(60).max(1);
            own.entry(t.singer).or_insert(mins);
            let partner = self.show.entry(t.entry).and_then(|e| self.show.partner(e));
            if let Some(p) = partner {
                duets.entry(p).or_insert(mins);
            }
        }
        for (p, mins) in duets {
            own.entry(p).or_insert(mins);
        }
        own
    }

    /// How long the songs in line take, for everyone's waits: each
    /// song's length as it played before, else a `.cdg`'s (from its size:
    /// CD+G plays 7,200 bytes a second), else the night's average.
    fn line_timing(&mut self, index: &LibraryIndex) -> super::phones::Timing {
        use super::phones::{Timing, DEFAULT_SONG_SECS};
        let card = if self.cards_on() { CARD_SECS } else { 0 };
        let gap = self.show.options.intro_secs + card;
        let first_in = if self.show.current().is_some() {
            let len = self.player.duration();
            let left = if len > 0.0 {
                let speed = self.player.adjust().tempo.max(1) as f64 / 100.0;
                ((len - self.player.position()).max(0.0) / speed) as u32
            } else {
                // Still loading (or waiting for the music to fade).
                let id = self.show.current().expect("checked").entry.song.id.clone();
                self.song_secs(index, &id).unwrap_or(DEFAULT_SONG_SECS)
            };
            Some(left + gap)
        } else {
            self.countdown
                .map(|at| at.saturating_duration_since(Instant::now()).as_secs() as u32)
        };
        let average = if self.played_secs.is_empty() {
            DEFAULT_SONG_SECS
        } else {
            (self.played_secs.values().map(|&s| s as u64).sum::<u64>()
                / self.played_secs.len() as u64) as u32
        };
        let mut secs = std::collections::HashMap::new();
        for t in self.show.line_up().into_iter().take(100) {
            let Some(id) = self.show.entry(t.entry).map(|e| e.song.id.clone()) else {
                continue;
            };
            secs.insert(t.entry, self.song_secs(index, &id).unwrap_or(average));
        }
        Timing {
            first_in,
            secs,
            gap,
        }
    }

    /// A song's length, if known: as it played tonight, else for a `.cdg`
    /// from its size (looked up once).
    fn song_secs(&mut self, index: &LibraryIndex, id: &Path) -> Option<u32> {
        if let Some(&s) = self.played_secs.get(id) {
            return Some(s);
        }
        *self.cdg_secs.entry(id.to_path_buf()).or_insert_with(|| {
            let f = &find_song(index, id)?.files;
            // A video plays instead of the .cdg, if there is one.
            let cdg = f.cdg.as_ref().filter(|_| f.video.is_none())?;
            let size = std::fs::metadata(cdg).ok()?.len();
            (size >= CDG_BYTES_PER_SEC).then_some((size / CDG_BYTES_PER_SEC) as u32)
        })
    }

    /// The host's request page as a QR code, when it's set and meant for
    /// the singer screen.
    fn ask_qr_texture(&mut self, ctx: &egui::Context) {
        let link = self
            .phone_prefs
            .ask_link()
            .filter(|_| self.phone_prefs.ask_link_on_screen);
        match link {
            Some(link) if self.ask_qr.as_ref().map(|(l, _)| l) != Some(&link) => {
                self.ask_qr = super::qr::image(&link).map(|img| {
                    let tex = ctx.load_texture("host_ask_qr", img, egui::TextureOptions::NEAREST);
                    (link, tex)
                });
            }
            Some(_) => {}
            None => self.ask_qr = None,
        }
    }

    /// The host's tip page as a QR code, when it's set and meant for the
    /// singer screen.
    fn tip_qr_texture(&mut self, ctx: &egui::Context) {
        let link = self
            .phone_prefs
            .tip_link()
            .filter(|_| self.phone_prefs.tip_on_screen);
        match link {
            Some(link) if self.tip_qr.as_ref().map(|(l, _)| l) != Some(&link) => {
                self.tip_qr = super::qr::image(&link).map(|img| {
                    let tex = ctx.load_texture("host_tip_qr", img, egui::TextureOptions::NEAREST);
                    (link, tex)
                });
            }
            Some(_) => {}
            None => self.tip_qr = None,
        }
    }

    /// Takes on a venue's settings (see `settings::Venue`): the sound
    /// output switches straight away, a song playing carrying on there;
    /// the phones' relay changes the next time the room opens.
    pub fn use_settings(
        &mut self,
        prefs: PlayerPrefs,
        music: MusicPrefs,
        look: super::look::ScreenPrefs,
        phones: PhonePrefs,
    ) {
        self.tap_test = None;
        self.player.set_volume(prefs.volume);
        self.player.set_leveling(prefs.level_songs);
        self.player.set_softening(prefs.soften_peaks);
        self.player.set_video_height(prefs.video_height as usize);
        self.player.set_screen_delay(prefs.screen_delay());
        self.player.set_mono(prefs.mono);
        self.player.set_tone(prefs.tone);
        self.player.set_music_device(prefs.music_device.clone());
        let device = prefs.device.clone();
        self.prefs = prefs;
        if let Err(e) = self.player.set_device(device) {
            self.warn(e);
        }
        let folders_changed = music.folders != self.music_prefs.folders;
        self.music_prefs = music;
        if folders_changed {
            self.music_folders_changed();
        }
        self.look = look;
        self.phone_prefs = phones;
    }

    pub fn prefs(&self) -> &PlayerPrefs {
        &self.prefs
    }

    fn tell(&mut self, msg: impl Into<String>) {
        self.message = Some((msg.into(), false));
    }

    pub(super) fn warn(&mut self, msg: impl Into<String>) {
        self.message = Some((msg.into(), true));
    }

    /// Stops playback and closes the singer screen (Host mode turned off).
    pub fn shut_down(&mut self) {
        self.player.stop();
        self.player.music_stop();
        self.music_lib = None;
        self.deferred = None;
        self.other = None;
        self.other_quieting = None;
        self.playing = None;
        self.screen_open = false;
        self.recorder.close();
        self.audience_win.close(&self.audience);
        self.screen.state().tex = None;
        self.countdown = None;
    }

    // ---- actions ----------------------------------------------------------

    /// Plays the show's current song.
    fn play_current(&mut self, index: &LibraryIndex) {
        self.card = None;
        self.keep_cheers();
        self.tally = Tally::default();
        self.tally_for = self.show.current().map(|c| c.started);
        let Some(c) = self.show.current() else { return };
        let id = c.entry.song.id.clone();
        let label = format!("{} - {}", c.entry.song.artist, c.entry.song.title);
        match find_song(index, &id) {
            Some(song) if song.files.playable() => {
                // The last song stops now (not when this one has loaded):
                // the screen shows who's up meanwhile.
                self.player.fade_out(self.prefs.stop_fade());
                // In the key and tempo this singer had it in last time.
                self.player.set_adjust(self.show.adjust_for(c.singer, &id));
                // As loud as the host set this song, whoever sings it.
                self.song_number = Some(song.number);
                self.player.set_song_db(self.volumes.get(song.number));
                if self.music_audible() {
                    // Background music fades out first; the song loads
                    // meanwhile and starts once it's quiet.
                    self.player.preload(id.clone(), &song.files);
                    self.deferred = Some((id.clone(), song.files.clone()));
                    self.music_target = 0.0;
                } else if self.other_playing() {
                    // Same for the host's music app, faded and paused
                    // through the system's media controls.
                    self.player.preload(id.clone(), &song.files);
                    self.deferred = Some((id.clone(), song.files.clone()));
                    let fade = self.music_prefs.fade_out_secs;
                    if let Some(o) = &mut self.other {
                        let seq = o.quiet(fade);
                        self.other_quieting = Some((seq, Instant::now()));
                        self.other_to_resume = true;
                    }
                } else {
                    self.player.music_stop();
                    self.music_gain = 0.0;
                    self.player.play(id.clone(), &song.files);
                }
                self.playing = Some(id);
                self.screen.state().tex = None;
            }
            _ => {
                self.show.cancel_current();
                self.hold_next();
                self.warn(format!(
                    "\"{label}\" isn't in the library any more (moved or deleted?). It's back in the queue."
                ));
            }
        }
    }

    pub fn start_next(&mut self, index: &LibraryIndex) {
        self.countdown = None;
        self.hold = None;
        if self.show.current().is_some() {
            self.show.finish_current(false);
        }
        if self.show.start_next().is_some() {
            self.play_current(index);
        } else {
            self.player.fade_out(self.prefs.stop_fade());
            self.playing = None;
            self.tell("Nobody's up: add a song for someone.");
        }
    }

    fn start_entry(&mut self, entry: EntryId, index: &LibraryIndex) {
        self.countdown = None;
        self.hold = None;
        if self.show.current().is_some() {
            self.show.finish_current(false);
        }
        if self.show.start_entry(entry).is_some() {
            self.play_current(index);
        }
    }

    /// The song played to the end. With auto-advance, if someone's already
    /// up, the singer screen shows who (name, song, a short countdown) and
    /// then their song starts, or straight away if the host set 0: the
    /// long countdown is only for starting again after a break.
    fn song_ended(&mut self, index: &LibraryIndex) {
        self.playing = None;
        self.player.stop();
        self.screen.state().tex = None;
        self.show_card();
        self.show.finish_current(true);
        if self.show.options.auto_advance_secs.is_some() && self.show.next().is_some() {
            // The crowd's card first, if there is one.
            let card = if self.card.is_some() { CARD_SECS } else { 0 };
            match self.show.options.intro_secs + card {
                0 => self.start_next(index),
                s => self.countdown = Some(Instant::now() + Duration::from_secs(s as u64)),
            }
        }
    }

    /// The crowd can cheer and the host wants the card after songs.
    fn cards_on(&self) -> bool {
        self.phone_prefs.reactions
            && self.phone_prefs.crowd_card
            && self.phones.is_open()
            && self.phones.logic.phones_here() > 0
    }

    /// Keeps the cheers with their song, for the recap.
    fn keep_cheers(&mut self) {
        if let Some(started) = self.tally_for {
            self.show.set_cheers(started, self.tally.0);
        }
    }

    /// The nights in the show (usually just tonight), oldest first.
    pub fn recaps(&self) -> Vec<Recap> {
        recap::nights(self.show.history(), |id| {
            self.show.singer(id).map(|s| s.name.clone())
        })
    }

    pub fn data_dir(&self) -> Option<&Path> {
        self.data_dir.as_deref()
    }

    /// The KJ's remote: what it asked for, then what it shows.
    fn remote_tick(&mut self, index: &LibraryIndex) {
        for c in self.phones.take_remote_commands() {
            self.remote_command(c, index);
        }
        if self.phones.remote_connected() {
            let st = self.remote_state();
            self.phones.send_remote_state(&st);
        }
    }

    /// Does what the remote asked, as its button on the laptop would. Its
    /// values are checked here: it's another device's say-so.
    fn remote_command(&mut self, c: super::remote::Command, index: &LibraryIndex) {
        use super::loudness::MAX_SONG_DB;
        use super::remote::Command;
        let singing = self.show.current().is_some() && self.playing.is_some();
        match c {
            Command::Ready => {}
            Command::Pause if singing && !self.player.is_paused() => self.player.pause(),
            Command::Resume if singing && self.player.is_paused() => self.player.resume(),
            Command::Stop if singing => self.stop(),
            Command::Next if self.show.current().is_some() || self.show.next().is_some() => {
                self.start_next(index)
            }
            Command::Volume { v } => {
                let v = f32::from(v.min(150)) / 100.0;
                self.player.set_volume(v);
                self.prefs.volume = v;
            }
            Command::SongDb { db } if singing => {
                self.set_song_db(db.clamp(-MAX_SONG_DB, MAX_SONG_DB))
            }
            Command::Music { on } => self.music_prefs.enabled = on,
            Command::Pad { id } if self.board.on_remote => self.pad_press(id),
            Command::PadsStop => self.player.pads_stop(),
            Command::Move { singer, up } => {
                let order = self.show.rotation_order();
                if let Some(pos) = order.iter().position(|&s| s == singer) {
                    let to = if up {
                        pos.checked_sub(1)
                    } else {
                        Some(pos + 1)
                    };
                    if let Some(to) = to.filter(|&t| t < order.len()) {
                        let _ = self.show.move_singer(singer, to);
                    }
                }
            }
            // Nothing to do it to (the song ended meanwhile...).
            _ => {}
        }
    }

    /// What the remote shows.
    fn remote_state(&self) -> super::remote::State {
        use super::remote::{Now, State, Up};
        let singing = self.show.current().is_some() && self.playing.is_some();
        let now = self.show.current().map(|c| Now {
            name: self.show.current_names(),
            artist: c.entry.song.artist.clone(),
            title: c.entry.song.title.clone(),
            paused: singing && self.player.is_paused(),
        });
        let up = self
            .show
            .rotation_order()
            .into_iter()
            .filter_map(|id| self.show.singer(id))
            .take(20)
            .map(|s| {
                let song = s.queue.first().map(|e| &e.song);
                Up {
                    id: s.id,
                    name: s.name.clone(),
                    artist: song.map(|s| s.artist.clone()).unwrap_or_default(),
                    title: song.map(|s| s.title.clone()).unwrap_or_default(),
                    away: s.away,
                }
            })
            .collect();
        State {
            now,
            countdown: self.countdown.map(|at| {
                at.saturating_duration_since(Instant::now())
                    .as_millis()
                    .div_ceil(1000) as u32
            }),
            can_start: self.show.current().is_none() && self.show.next().is_some(),
            volume: (self.player.volume() * 100.0).round() as u16,
            song_db: singing.then(|| self.player.song_db()),
            max_db: super::loudness::MAX_SONG_DB,
            music: self.music_prefs.enabled,
            up,
            pads: self
                .board
                .pads
                .iter()
                .filter(|_| self.board.on_remote)
                .map(|p| super::remote::Pad {
                    id: p.id,
                    name: p.name.clone(),
                })
                .collect(),
        }
    }

    /// Plays sound board pad `id`, over whatever's on.
    pub(super) fn pad_press(&mut self, id: u32) {
        use super::soundboard::{decode, file_path, PadSound};
        let Some(pad) = self.board.pad(id).cloned() else {
            return;
        };
        if !self.board_clips.contains_key(&pad.sound) {
            let clip = match &pad.sound {
                PadSound::Builtin { sound } => Ok(super::soundboard::Clip {
                    pcm: sound.pcm().into(),
                    channels: 1,
                    rate: super::soundboard::RATE,
                }),
                PadSound::File { file } => match self.data_dir() {
                    Some(dir) => decode(&file_path(dir, file)),
                    None => Err("There's no folder for the sound board's sounds.".into()),
                },
            };
            match clip {
                Ok(c) => {
                    self.board_clips.insert(pad.sound.clone(), c);
                }
                Err(e) => return self.warn(format!("\"{}\": {e}", pad.name)),
            }
        }
        let clip = self.board_clips.get(&pad.sound).expect("added").clone();
        let gain = self.board.volume_pct as f32 / 100.0 * pad.volume_pct as f32 / 100.0;
        if let Err(e) = self.player.pad_play(id, &clip, gain) {
            self.warn(e);
        }
    }

    /// Clears the night, keeping its recap.
    fn new_night(&mut self) {
        self.player.fade_out(self.prefs.stop_fade());
        self.playing = None;
        self.countdown = None;
        // Stopped by this: part of the night all the same.
        self.show.finish_current(false);
        self.show.stamp(unix_now());
        self.keep_cheers();
        self.card = None;
        let nights = self.recaps();
        self.people.new_night(&nights);
        if let Some(dir) = self.data_dir.clone() {
            for r in nights {
                if let Err(e) = recap::keep(&dir, &r, unix_now()) {
                    self.warn(format!("Couldn't keep the night's recap: {e}"));
                }
            }
        }
        self.nights_changed = true;
        self.past_nights_changed();
        self.show.new_night();
        self.phones.logic.new_night();
        self.phones.remote_new_night();
    }

    /// Everyone known by name, the latest here first: who has sung, then
    /// regulars who haven't.
    pub fn known_people(&self) -> Vec<Person> {
        let mut people = self.people.list(&self.recaps());
        let names: HashSet<String> = people.iter().map(|p| p.name.to_lowercase()).collect();
        for r in self.phones.logic.regulars.list() {
            if !names.contains(&r.name.to_lowercase()) {
                people.push(Person {
                    name: r.name.clone(),
                    ..Default::default()
                });
            }
        }
        people
    }

    /// A night was kept, or its recap deleted.
    pub fn past_nights_changed(&mut self) {
        self.past = None;
    }

    /// How often each song has been sung here, over all nights.
    pub fn sung(&mut self, index: &LibraryIndex) -> Arc<Sung> {
        let last = self.show.history().last();
        let ended = last.map_or(0, |p| p.ended);
        let on = self.is_tonight();
        // Singers and queues change all the time: only songs sung count.
        let sung = self.show.history().len();
        let key = (index.generation, sung, ended, on);
        if self.past.is_some() && self.sung.0 == key {
            return self.sung.1.clone();
        }
        let show = self.recaps();
        let dir = self.data_dir.clone();
        let past = self.past.get_or_insert_with(|| {
            let kept = dir.as_deref().map(recap::kept).unwrap_or_default();
            kept.into_iter().map(|(_, r)| r).collect()
        });
        let mut sung = popular::count(past, &show, on, index);
        sung.version = self.sung.1.version + 1;
        self.sung = (key, Arc::new(sung));
        self.sung.1.clone()
    }

    /// Starts [`AgainCache`] over if something changed.
    fn check_again(&mut self, index: &LibraryIndex) {
        let ended = self.show.history().last().map_or(0, |p| p.ended);
        let key = (
            index.generation,
            self.show.clock(),
            ended,
            self.people.changes(),
        );
        if self.again.key != key {
            self.again = AgainCache {
                key,
                ..Default::default()
            };
        }
    }

    /// Is the show's last night tonight?
    fn is_tonight(&self) -> bool {
        self.show.history().last().is_some_and(|p| {
            // A gap as long as between nights: tonight hasn't begun.
            p.ended == 0 || unix_now() < p.ended.saturating_add(recap::GAP)
        })
    }

    /// Everyone who sang on another night, in small letters.
    fn earlier_names(&mut self, index: &LibraryIndex) -> Arc<HashSet<String>> {
        self.check_again(index);
        if self.again.earlier.is_none() {
            let mut nights = self.recaps();
            if self.is_tonight() {
                nights.pop();
            }
            let people = self.people.list(&nights);
            let names = people.iter().map(|p| p.name.to_lowercase()).collect();
            self.again.earlier = Some(Arc::new(names));
        }
        self.again.earlier.clone().expect("just made")
    }

    /// The songs someone sang before, the latest first.
    pub fn sang_before(&mut self, name: &str, index: &LibraryIndex) -> Arc<Vec<Again>> {
        self.check_again(index);
        let name = super::protocol::clean_name(name).to_lowercase();
        if let Some(list) = self.again.lists.get(&name) {
            return list.clone();
        }
        if self.again.people.is_none() {
            self.again.people = Some(self.people.list(&self.recaps()));
        }
        if self.finder.0 != Some(index.generation) {
            self.finder = (Some(index.generation), Finder::new(index));
        }
        let mut people = self.again.people.iter().flatten();
        let person = people.find(|p| p.name.to_lowercase() == name);
        let songs = person.map(|p| super::people::again(p, &self.finder.1, index));
        let list = Arc::new(songs.unwrap_or_default());
        self.again.lists.insert(name, list.clone());
        list
    }

    /// Queues a song someone sang before, in the key and tempo they last
    /// sang it in. They're added to the show if they aren't in it yet.
    pub fn sing_again(&mut self, name: &str, again: &Again) {
        let Some(song) = again.song.clone() else {
            return;
        };
        match self.show.singer_or_add(name) {
            Ok(id) => {
                let id_of_song = song.id.clone();
                self.queue(id, song);
                self.show.set_adjust(id, &id_of_song, again.adjust);
                let adjust = adjust_text(again.adjust);
                if let Some((text, _)) = self.message.as_mut().filter(|_| !adjust.is_empty()) {
                    text.push_str(&format!(" In their {adjust}."));
                }
            }
            Err(e) => self.warn(e.to_string()),
        }
    }

    /// The names to suggest while one is typed: tonight's singers first.
    fn known_names(&self) -> Vec<Known> {
        let tonight = self.show.singers().iter().map(|s| Known {
            name: s.name.clone(),
            hint: "here tonight".into(),
        });
        let before = self.known_people();
        tonight
            .chain(before.into_iter().map(|p| Known {
                hint: about(&p),
                name: p.name,
            }))
            .collect()
    }

    /// Forgets someone: what they sang, and the regular with their name.
    pub fn forget_person(&mut self, name: &str) {
        self.people.forget(name, &self.recaps());
        let regulars = &mut self.phones.logic.regulars;
        if let Some(id) = regulars.named(name).map(|r| r.id) {
            regulars.forget(id);
        }
    }

    pub fn forget_everyone(&mut self) {
        self.people.forget_all(&self.recaps());
        let regulars = &mut self.phones.logic.regulars;
        let ids: Vec<u64> = regulars.list().iter().map(|r| r.id).collect();
        for id in ids {
            regulars.forget(id);
        }
    }

    /// Puts up the crowd's card for the current song, which is ending.
    fn show_card(&mut self) {
        self.card = None;
        if !self.cards_on() {
            return;
        }
        let Some(c) = self.show.current() else { return };
        let name = self.show.current_names();
        if name.is_empty() {
            return;
        }
        self.card = Some(CheerCard {
            singers: self.singing_now(),
            name,
            song: format!("{} - {}", c.entry.song.title, c.entry.song.artist),
            until: Instant::now() + Duration::from_secs(CARD_SECS as u64),
        });
    }

    /// Whose song is on now: both singers, for a duet.
    fn singing_now(&self) -> Vec<SingerId> {
        self.show
            .current()
            .map(|c| [Some(c.singer), c.partner].into_iter().flatten().collect())
            .unwrap_or_default()
    }

    /// Who guests can cheer for: whoever is singing, or just has.
    fn cheer_for(&self) -> Vec<SingerId> {
        if !self.phone_prefs.reactions {
            Vec::new()
        } else if self.playing.is_some() {
            if self.karaoke_loading() {
                Vec::new()
            } else {
                self.singing_now()
            }
        } else {
            self.card
                .as_ref()
                .map(|c| c.singers.clone())
                .unwrap_or_default()
        }
    }

    /// Holds whoever is up next (see `hold`).
    fn hold_next(&mut self) {
        self.hold = Some(self.show.next().map(|t| t.entry));
    }

    /// Stops the song (counted as sung, but no auto-advance).
    fn stop(&mut self) {
        // (Not a song that hadn't started.)
        if self.playing.is_some() && !self.karaoke_loading() {
            self.show_card();
        }
        self.deferred = None;
        self.player.fade_out(self.prefs.stop_fade());
        self.playing = None;
        self.countdown = None;
        self.show.finish_current(false);
        self.hold_next();
    }

    /// Recording: the input open while it's on, and a take running while a
    /// singer's song plays (held while it's paused). Each frame.
    fn record_tick(&mut self) {
        for f in self.recorder.finished() {
            match f {
                Ok(path) => self.rec_last = Some(path),
                Err(e) => self.warn(e),
            }
        }
        let p = &self.prefs.record;
        if !p.on {
            if self.recorder.is_open() {
                self.recorder.close();
            }
            self.rec_error = None;
            return;
        }
        if let Err(e) = self.recorder.open(p.input.as_deref()) {
            if self.rec_error.as_ref() != Some(&e) {
                self.warn(format!("Not recording: {e}"));
                self.rec_error = Some(e);
            }
            return;
        }
        if self.rec_error.take().is_some() {
            self.tell("Recording: the sound input works now.");
        }
        let now = self
            .show
            .current()
            .filter(|_| self.playing.is_some() && !self.karaoke_loading())
            .map(|c| c.started);
        self.record_follow(now, self.player.is_paused());
    }

    /// A take for the song started at `now` (`Current::started`; `None`:
    /// no song playing), the last one ended.
    fn record_follow(&mut self, now: Option<u64>, paused: bool) {
        if self.recorder.take_key() != now && (now.is_none() || now != self.rec_failed) {
            self.recorder.end();
            if let Some(c) = self.show.current().filter(|_| now.is_some()) {
                let night = self
                    .rec_night
                    .get_or_insert_with(|| chrono::Local::now().format("%Y-%m-%d").to_string());
                let dir = self.prefs.record.folder().map(|d| d.join(night.as_str()));
                let clock = chrono::Local::now().format("%H-%M").to_string();
                let song = &c.entry.song;
                let name = super::recorder::file_name(
                    &clock,
                    &self.show.current_names(),
                    &song.title,
                    &song.artist,
                );
                let began = match dir {
                    Some(dir) => self.recorder.begin(c.started, &dir, &name),
                    None => Err("There's no folder to put recordings in.".into()),
                };
                if let Err(e) = began {
                    self.rec_failed = now;
                    self.warn(format!("Not recording this song: {e}"));
                }
            }
        }
        self.recorder.pause(paused);
    }

    /// Undoes starting the song: back to the front of the singer's queue.
    fn put_back(&mut self) {
        self.deferred = None;
        self.player.fade_out(self.prefs.stop_fade());
        self.playing = None;
        self.countdown = None;
        self.show.cancel_current();
        self.hold_next();
    }

    pub fn queue(&mut self, singer: SingerId, song: SongRef) {
        let repeat = self.show.options.warn_repeats && self.show.sung_tonight(&song);
        let title = song.title.clone();
        match self.show.queue_song(singer, song.clone(), None, false) {
            Ok(_) => {
                let name = self
                    .show
                    .singer(singer)
                    .map(|s| s.name.clone())
                    .unwrap_or_default();
                if repeat {
                    self.warn(format!(
                        "Queued \"{title}\" for {name} - note it was already sung tonight."
                    ));
                } else {
                    self.tell(format!("Queued \"{title}\" for {name}."));
                }
            }
            Err(ShowError::QueueFull(n)) => {
                // The operator can go over the limit: they asked for it.
                let _ = self.show.queue_song(singer, song, None, true);
                self.warn(format!(
                    "Queued \"{title}\" (over the limit of {n} songs a singer)."
                ));
            }
            Err(e) => self.warn(e.to_string()),
        }
    }

    pub fn queue_by_id(&mut self, singer: SingerId, id: &Path, index: &LibraryIndex) {
        if let Some(s) = find_song(index, id) {
            self.queue(singer, song_ref(s));
        }
    }

    /// Asks for a new singer's name, then queues `song` for them.
    pub fn queue_for_new_singer(&mut self, id: &Path, index: &LibraryIndex) {
        if let Some(s) = find_song(index, id) {
            self.new_singer = Some(NewSingerDialog {
                song: song_ref(s),
                name: String::new(),
                names: Suggestions::default(),
                focused: false,
            });
        }
    }

    // ---- picking someone at random ------------------------------------------

    /// Who's here to be picked: the singers in rotation order, without
    /// anyone who's away.
    pub fn pick_candidates(&self) -> Vec<String> {
        self.show
            .rotation_order()
            .into_iter()
            .filter_map(|id| self.show.singer(id))
            .filter(|s| !s.away)
            .map(|s| s.name.clone())
            .collect()
    }

    /// A spin can take the singer screen: no song playing or loading.
    pub fn can_pick(&self) -> bool {
        self.playing.is_none()
    }

    /// Spins `names` on the singer screen and returns who it'll land on
    /// (decided now). Any countdown to the next singer waits until it's
    /// closed. `None` with no names, or while a song plays.
    pub fn start_pick(
        &mut self,
        names: Vec<String>,
        heading: String,
        picked: Vec<String>,
    ) -> Option<String> {
        if names.is_empty() || !self.can_pick() {
            return None;
        }
        let spin = super::wheel::Spin::new(names);
        let winner = spin.names[spin.winner].clone();
        self.spin(spin, heading, picked, String::new());
        Some(winner)
    }

    /// The songs a spin can land on: every one guests can see and that
    /// plays, but none that was sung tonight or is in line (nor another
    /// copy of it).
    fn songs_to_pick<'a>(&self, index: &'a LibraryIndex) -> Vec<&'a Song> {
        let queued = self.show.singers().iter().flat_map(|s| &s.queue);
        let used: HashSet<&Path> = queued
            .map(|e| &e.song)
            .chain(self.show.history().iter().map(|p| &p.song))
            .chain(self.show.current().map(|c| &c.entry.song))
            .map(|s| s.id.as_path())
            .collect();
        let name = |s: &'a Song| (s.sort_artist.as_str(), s.sort_title.as_str());
        let used: HashSet<_> = index
            .songs
            .iter()
            .filter(|s| used.contains(s.id.as_path()))
            .map(name)
            .collect();
        index
            .songs
            .iter()
            .filter(|s| s.listed() && s.files.playable() && !s.title.trim().is_empty())
            .filter(|s| !used.contains(&name(s)))
            .collect()
    }

    /// Spins a reel of songs on the singer screen for `who` to sing, and
    /// returns the one it'll land on (decided now). It's one of the whole
    /// library ([`Self::songs_to_pick`]), and not one they `passed` on
    /// while there are others. `None` with no songs, or while a song plays.
    pub fn start_song_pick(
        &mut self,
        index: &LibraryIndex,
        who: &str,
        passed: &[PathBuf],
    ) -> Option<SongRef> {
        if !self.can_pick() {
            return None;
        }
        let mut songs = self.songs_to_pick(index);
        if songs.iter().any(|s| !passed.contains(&s.id)) {
            songs.retain(|s| !passed.contains(&s.id));
        }
        // A handful go past, drawn from all of them: any song can win.
        for i in 0..songs.len().min(REEL_SONGS) {
            let j = i + super::wheel::random_below(songs.len() - i);
            songs.swap(i, j);
        }
        songs.truncate(REEL_SONGS);
        if songs.is_empty() {
            return None;
        }
        let spin = super::wheel::Spin::songs(songs.iter().map(|s| song_name(s)).collect());
        let song = song_ref(songs[spin.winner]);
        let result = format!("{who} sings {}!", spin.names[spin.winner]);
        self.spin(spin, format!("What will {who} sing?"), Vec::new(), result);
        Some(song)
    }

    /// Puts a spin on the singer screen, ticking.
    fn spin(
        &mut self,
        spin: super::wheel::Spin,
        heading: String,
        picked: Vec<String>,
        result: String,
    ) {
        self.countdown = None;
        let sound = match self.player.effect_play(spin.ticks(), super::wheel::RATE) {
            Ok(()) => true,
            Err(e) => {
                self.warn(format!("The wheel spins without its ticks: {e}"));
                false
            }
        };
        self.pick = Some(PickRun {
            spin,
            heading,
            picked,
            result,
            started: Instant::now(),
            sound,
        });
    }

    /// Seconds into the spin, as the screen shows it: the ticks' own clock
    /// (so the two match), held back by the screen delay like a song.
    fn pick_t(&self, run: &PickRun) -> f64 {
        let delay = self.player.screen_delay();
        let clock = match self.player.effect_position() {
            Some(p) if run.sound => p,
            _ => run.started.elapsed().as_secs_f64(),
        };
        (clock - delay).max(0.0)
    }

    /// The spin on screen: `Some(true)` once it has stopped.
    pub fn pick_landed(&self) -> Option<bool> {
        self.pick.as_ref().map(|r| r.spin.done(self.pick_t(r)))
    }

    /// Takes the spin off the singer screen.
    pub fn end_pick(&mut self) {
        if self.pick.take().is_some() {
            self.player.effect_stop();
        }
    }

    /// Everyone, for the library's "Queue for…" menu.
    pub fn singer_names(&self) -> Vec<(SingerId, String)> {
        self.show
            .rotation_order()
            .into_iter()
            .filter_map(|id| self.show.singer(id).map(|s| (id, s.name.clone())))
            .collect()
    }

    // ---- every frame ------------------------------------------------------

    /// Runs playback, auto-advance, preloading, the phones and saving.
    /// Call every frame while Host mode is on, before
    /// [`Self::show_singer_screen`]. No drawing, so it can run while the
    /// app's window is minimized or hidden behind others (eframe's
    /// `App::logic`), when no frames are drawn: phones keep queueing and
    /// songs keep advancing.
    /// `host_visible`: the Host screen is showing (background music only
    /// plays while it is, or while the singer screen is open).
    pub fn logic(&mut self, ctx: &egui::Context, index: &LibraryIndex, host_visible: bool) {
        for ev in self.player.poll() {
            match ev {
                PlayerEvent::Started(id) => {
                    self.screen.state().tex = None;
                    // Its real length, for the phones' Line-up.
                    let len = self.player.duration();
                    if len >= 1.0 {
                        self.played_secs.insert(id, len as u32);
                    }
                }
                PlayerEvent::Failed(id, e) => {
                    if self.playing.as_ref() == Some(&id) {
                        self.playing = None;
                        let who = self.show.current_names();
                        self.show.cancel_current();
                        self.hold_next();
                        self.warn(format!(
                            "Couldn't play {who}'s song: {e} It's back in their queue."
                        ));
                    }
                }
                PlayerEvent::Ended(id) => {
                    if self.playing.as_ref() == Some(&id) {
                        self.song_ended(index);
                    }
                }
            }
        }
        if self.player.is_fading() {
            ctx.request_repaint_after(Duration::from_millis(15));
        }
        self.record_tick();
        if let Some(c) = &self.card {
            let left = c.until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                self.card = None;
            } else {
                ctx.request_repaint_after(left);
            }
        }
        // (Not for every cheer while the card is up: each change is saved.)
        if self.card.is_none() {
            self.keep_cheers();
        }
        // Someone else is up next: any hold is over.
        let next = self.show.next().map(|t| t.entry);
        if self.hold.is_some_and(|held| held != next) {
            self.hold = None;
        }
        let has_next = next.is_some();
        // Nothing playing and someone's up (the first song of the night, or
        // someone joined while the music played): count down as after a
        // song.
        // A song started (from the keyboard, say): the spin is over.
        if self.playing.is_some() {
            self.end_pick();
        }
        if let Some(run) = &self.pick {
            if !run.spin.done(self.pick_t(run)) {
                ctx.request_repaint();
            }
        }
        if let Some(secs) = self.show.options.auto_advance_secs {
            if has_next
                && self.pick.is_none()
                && self.hold.is_none()
                && self.countdown.is_none()
                && self.playing.is_none()
                && self.show.current().is_none()
            {
                self.countdown = Some(Instant::now() + Duration::from_secs(secs as u64));
            }
        }
        if let Some(at) = self.countdown {
            if self.show.next().is_none() {
                self.countdown = None;
            } else if Instant::now() >= at {
                self.start_next(index);
            } else {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
        }
        // Get the next song ready while this one plays.
        let next = self.show.next();
        if next.map(|t| t.entry) != self.preloaded_for {
            self.preloaded_for = next.map(|t| t.entry);
            if let Some(e) = next.and_then(|t| self.show.entry(t.entry)) {
                if let Some(song) = find_song(index, &e.song.id).filter(|s| s.files.playable()) {
                    self.player.preload(song.id.clone(), &song.files);
                }
            }
        }
        self.tap_test_tick();
        self.player.sync_clock();
        for key in self.update_screen(ctx) {
            self.shortcut(key, index);
        }
        for key in self.update_audience(ctx, index) {
            self.shortcut(key, index);
        }
        if self.playing.is_some() {
            ctx.request_repaint();
        }
        self.music_tick(ctx, host_visible);
        let singing = self.playing.is_some() || self.countdown.is_some();
        self.loud_report.tick(singing);
        self.phones_tick(ctx, index);
        self.save_if_changed();
    }

    /// The singer screen's window, while it's open. Drawing: only from
    /// the app's `ui`, after [`Self::logic`].
    /// A karaoke song is loading, playing or paused.
    pub fn song_on(&self) -> bool {
        self.playing.is_some()
    }

    pub fn show_singer_screen(&mut self, ctx: &egui::Context) {
        if self.screen_open {
            self.singer_screen(ctx);
        } else {
            self.screen_opened_at = None;
        }
        if !self.look.audience.on && self.audience_win.open {
            // Turned off in the settings.
            self.audience_win.close(&self.audience);
        }
        self.audience_win
            .show(ctx, &self.audience, self.prefs.audience_pos);
    }

    /// What the audience screen shows now: who's singing and what, and
    /// who's next, with about how long until they're up.
    pub(super) fn audience_view(&mut self, index: &LibraryIndex) -> super::audience::AudienceView {
        use super::audience::{wait_text, AudienceView, Slot};
        let p = self.look.audience.clone();
        let song_text = |e: &super::rotation::Entry| {
            let (t, a) = (e.song.title.trim(), e.song.artist.trim());
            match (t.is_empty(), a.is_empty()) {
                (false, false) => format!("{t} - {a}"),
                (false, true) => t.to_string(),
                _ => a.to_string(),
            }
        };
        let now = self.show.current().map(|c| Slot {
            names: self.show.current_names(),
            song: p.now_song.then(|| song_text(&c.entry)),
            wait: None,
        });
        let timing = self.line_timing(index);
        let next = timing
            .starts(&self.show)
            .take(40)
            .map(|(t, at)| Slot {
                names: self.show.turn_names(&t),
                song: self.show.entry(t.entry).filter(|_| p.songs).map(song_text),
                wait: at.filter(|_| p.waits).map(wait_text),
            })
            .collect();
        AudienceView {
            now,
            next,
            room_open: self.phones.is_open(),
        }
    }

    /// Tells the audience screen what to show (twice a second at most:
    /// the waits are worked out from the songs' lengths), and acts on
    /// what happened in its window. Returns the shortcuts pressed there.
    fn update_audience(&mut self, ctx: &egui::Context, index: &LibraryIndex) -> Vec<Shortcut> {
        if !self.audience_win.open {
            self.audience_at = None;
            return Vec::new();
        }
        let due = self
            .audience_at
            .is_none_or(|at| at.elapsed() >= Duration::from_millis(500));
        let events = if due {
            self.audience_at = Some(Instant::now());
            let p = self.look.audience.clone();
            self.audience_backdrop
                .update(ctx, self.data_dir.as_deref(), p.picture);
            let view = self.audience_view(index);
            let codes = super::audience::codes_for(&p, self.playing.is_some(), &self.owned_codes());
            let look = super::audience::owned_look(&p, self.audience_backdrop.tex.clone());
            let line = p.line(&self.idle_names());
            let mut st = self.audience.state();
            let changed =
                st.view != view || st.codes != codes || st.look != look || st.line != line;
            st.view = view;
            st.codes = codes;
            st.look = look;
            st.line = line;
            st.chrome.fullscreen = self.audience_win.fullscreen;
            if changed {
                self.audience_win.changed(ctx);
            }
            std::mem::take(&mut st.chrome.events)
        } else {
            std::mem::take(&mut self.audience.state().chrome.events)
        };
        let shortcuts = events.shortcuts.clone();
        self.audience_win
            .handle(ctx, &self.audience, events, &mut self.prefs.audience_pos);
        shortcuts
    }

    /// Music is playing and can be heard (so a karaoke song waits for it
    /// to fade out).
    fn music_audible(&self) -> bool {
        self.player.music_active() && self.music_gain > 0.001
    }

    /// The host's music app is playing (and is the music source).
    fn other_playing(&self) -> bool {
        self.other
            .as_ref()
            .is_some_and(|o| o.status().apps.iter().any(|a| a.playing))
    }

    /// The karaoke song is loading or waiting for the music to fade.
    fn karaoke_loading(&self) -> bool {
        self.deferred.is_some() || self.player.is_loading()
    }

    /// Starts, fades and stops the background music. See the module docs
    /// of `music.rs`.
    fn music_tick(&mut self, ctx: &egui::Context, host_visible: bool) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32();
        self.last_tick = now;
        let p = self.music_prefs.clone();
        if self.other_tick(ctx, host_visible, now) {
            return;
        }
        // The folder watcher runs while music is on and has folders.
        let want_lib = p.enabled && p.source == MusicSource::Folders && !p.folders.is_empty();
        match (&self.music_lib, want_lib) {
            (None, true) => {
                let c = ctx.clone();
                self.music_lib = Some(MusicLibrary::start(
                    p.folders.clone(),
                    Box::new(move || c.request_repaint()),
                ));
            }
            (Some(_), false) => self.music_lib = None,
            _ => {}
        }
        // (Background music waits for a stopped song to fade out.)
        let busy = self.playing.is_some() || self.player.is_fading();
        if busy {
            self.idle_since = now;
        }
        let allowed = p.enabled && (host_visible || self.screen_open);
        if let Some(e) = self.player.music_poll() {
            self.warn(e);
        }
        if !allowed || busy || self.music_skip {
            self.music_target = 0.0;
        } else if self.player.music_active() {
            self.music_target = 1.0;
            if self.player.music_ended() {
                // Straight on to the next track, no gap.
                self.start_track(1.0);
            }
        } else if now.duration_since(self.idle_since).as_secs() >= p.wait_secs as u64 {
            if self.start_track(0.0) {
                self.music_target = 1.0;
            }
        } else if self.music_lib.is_some() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        // The next track is measured while this one plays.
        if self.next_track.is_none() && self.player.music_title().is_some() {
            if let Some(lib) = &self.music_lib {
                self.next_track = self.shuffle.next(&lib.index());
                if let Some(t) = &self.next_track {
                    self.player.music_prepare(t.clone());
                }
            }
        }
        // Nothing else may be drawing: wake up to see that a track has loaded,
        // or ended.
        if self.player.music_active() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        // Fade towards the target (in: once there's something to hear).
        let loading = self.player.music_active() && self.player.music_title().is_none();
        if self.music_gain != self.music_target && !(loading && self.music_target > self.music_gain)
        {
            let secs = if self.music_target > self.music_gain {
                p.fade_in_secs
            } else if self.music_skip {
                // Skipping a track shouldn't feel sluggish.
                p.fade_out_secs.min(1.0)
            } else {
                p.fade_out_secs
            };
            let step = (dt / secs.max(0.05)).min(MAX_FADE_STEP);
            self.music_gain = if self.music_target > self.music_gain {
                (self.music_gain + step).min(self.music_target)
            } else {
                (self.music_gain - step).max(self.music_target)
            };
            ctx.request_repaint();
        }
        // Equal-loudness-ish curve: a linear volume ramp sounds like it
        // drops off a cliff at the end.
        let mut fade = self.music_gain * self.music_gain;
        if self.tap_test_running() {
            // Only the clicks, or there's no beat to tap to.
            fade = 0.0;
        }
        self.player.music_set_volume(p.volume, fade);
        if self.music_gain <= 0.0 && self.music_target <= 0.0 && self.player.music_active() {
            self.player.music_stop();
            if self.music_skip {
                self.music_skip = false;
                if allowed && !busy && self.start_track(0.0) {
                    self.music_target = 1.0;
                }
            }
        }
        // The karaoke song waiting on the fade-out goes now.
        if !self.music_audible() {
            if let Some((id, files)) = self.deferred.take() {
                self.player.music_stop();
                self.player.play(id, &files);
            }
        }
    }

    /// Background music from the host's own music app. Returns true when
    /// that's the source (and folder music is off).
    fn other_tick(&mut self, ctx: &egui::Context, host_visible: bool, now: Instant) -> bool {
        let p = &self.music_prefs;
        let use_other = p.enabled && p.source == MusicSource::OtherApp;
        match (&self.other, use_other) {
            (None, true) => {
                let c = ctx.clone();
                self.other = Some(OtherApps::start(Box::new(move || c.request_repaint())));
            }
            (Some(_), false) => {
                self.other = None;
                self.other_quieting = None;
                self.other_to_resume = false;
            }
            _ => {}
        }
        let Some(other) = &self.other else {
            return false;
        };
        // Folder music never plays alongside.
        if self.player.music_active() {
            self.player.music_stop();
            self.music_gain = 0.0;
        }
        let status = other.status();
        // The song waiting on the fade-out goes once the app is paused -
        // or after a while regardless (an app that ignores the request
        // mustn't hold up the singer).
        if let Some((seq, asked)) = self.other_quieting {
            let gave_up = now.duration_since(asked).as_secs_f32() > p.fade_out_secs + 4.0;
            if status.quiet_done >= seq || gave_up {
                self.other_quieting = None;
                if let Some((id, files)) = self.deferred.take() {
                    self.player.play(id, &files);
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
        let busy = self.playing.is_some() || self.player.is_fading();
        if busy {
            self.idle_since = now;
        }
        let allowed = host_visible || self.screen_open;
        if self.other_to_resume && allowed && !busy {
            if now.duration_since(self.idle_since).as_secs() >= p.wait_secs as u64 {
                self.other_to_resume = false;
                other.resume(p.fade_in_secs);
            } else {
                ctx.request_repaint_after(Duration::from_millis(500));
            }
        }
        true
    }

    /// Starts the next shuffled track at fade level `gain`. False if
    /// there's nothing to play.
    fn start_track(&mut self, gain: f32) -> bool {
        let Some(lib) = &self.music_lib else {
            return false;
        };
        let ix = lib.index();
        // (The one dealt early may have been deleted since.)
        let early = self.next_track.take().filter(|t| ix.tracks.contains(t));
        match early.or_else(|| self.shuffle.next(&ix)) {
            Some(path) => {
                self.music_gain = gain;
                self.player
                    .music_play(path, self.music_prefs.volume, gain * gain);
                true
            }
            None => {
                // Nothing to play (yet): try again after the wait.
                self.music_gain = 0.0;
                self.idle_since = Instant::now();
                false
            }
        }
    }

    /// Skips to another background track (fading this one out).
    fn music_skip(&mut self) {
        if let Some(o) = &self.other {
            o.next();
        } else if self.player.music_active() {
            self.music_skip = true;
        }
    }

    /// The folders changed in settings.
    pub fn music_folders_changed(&mut self) {
        if let Some(lib) = &self.music_lib {
            lib.set_roots(self.music_prefs.folders.clone());
        }
    }

    /// Track count and state for the settings window.
    pub fn music_status(&self) -> String {
        let p = &self.music_prefs;
        if !p.enabled {
            return "Background music is off.".into();
        }
        if p.source == MusicSource::OtherApp {
            return match &self.other {
                None => "Starting…".into(),
                Some(o) => {
                    let st = o.status();
                    if let Some(pr) = st.problem {
                        format!("⚠ Can't reach the system's media controls: {pr}")
                    } else if st.apps.is_empty() {
                        NO_APP_NOTE.into()
                    } else {
                        let names: Vec<String> = st
                            .apps
                            .iter()
                            .map(|a| {
                                if a.playing {
                                    format!("{} (playing)", a.name)
                                } else {
                                    a.name.clone()
                                }
                            })
                            .collect();
                        format!("Found: {}", names.join(", "))
                    }
                }
            };
        }
        if p.folders.is_empty() {
            return "Add a music folder to play background music.".into();
        }
        match &self.music_lib {
            None => "Starting…".into(),
            Some(lib) => {
                let ix = lib.index();
                let mut t = if ix.scanning {
                    "Looking for music…".to_string()
                } else {
                    let n = ix.tracks.len();
                    let mut t = format!(
                        "{n} track{} · watching for changes",
                        if n == 1 { "" } else { "s" }
                    );
                    if ix.network {
                        t.push_str(&format!(
                            " (network folders: changes made from other computers show up within {} minutes)",
                            super::music::PERIODIC_RESCAN.as_secs() / 60
                        ));
                    }
                    t
                };
                for pr in ix.problems {
                    t.push_str(&format!("\n⚠ {pr}"));
                }
                t
            }
        }
    }

    fn save_if_changed(&mut self) {
        if let Err(e) = self.people.save(self.data_dir.as_deref()) {
            self.warn(format!("Couldn't save the known singers: {e}"));
        }
        self.show.stamp(unix_now());
        if self.saved.as_ref() == Some(&self.show) {
            return;
        }
        match showfile::save(self.data_dir.as_deref(), &self.show) {
            Ok(()) => self.save_error = None,
            Err(e) => {
                if self.save_error.is_none() {
                    self.warn(format!("Couldn't save the show ({e}). It carries on, but a crash would lose changes."));
                }
                self.save_error = Some(e.to_string());
            }
        }
        self.saved = Some(self.show.clone());
    }

    /// Who the "Up next" screen is about, if it's showing.
    fn up_next_singers(&self) -> Vec<SingerId> {
        if self.playing.is_some() && !self.karaoke_loading() {
            return Vec::new();
        }
        if self.playing.is_some() && self.show.current().is_some() {
            return self.singing_now();
        }
        let Some(t) = self.show.next() else {
            return Vec::new();
        };
        let partner = self.show.entry(t.entry).and_then(|e| self.show.partner(e));
        [Some(t.singer), partner].into_iter().flatten().collect()
    }

    /// Birthdays and first times among `singers`, for their "Up next"
    /// screen. A first time shows only before their first song: while
    /// they're next with none sung, or while it loads.
    fn cheers_for(&self, singers: &[SingerId]) -> Vec<(Celebrate, String)> {
        let loading = self.playing.is_some();
        singers
            .iter()
            .filter_map(|&id| self.show.singer(id))
            .filter_map(|s| {
                let c = s.celebrate?;
                let first_turn = if loading { s.sung <= 1 } else { s.sung == 0 };
                (c == Celebrate::Birthday || first_turn).then(|| (c, s.name.clone()))
            })
            .collect()
    }

    /// What the singer screen shows now.
    fn screen_view(&self) -> ScreenView {
        if self.playing.is_some() && !self.karaoke_loading() {
            let names = |on: bool, name: String| (on && !name.is_empty()).then_some(name);
            let next = self.show.next();
            return ScreenView::Picture {
                error: self.player.picture_error(),
                singing: names(self.look.song_singer, self.show.current_names()),
                next: names(
                    self.look.song_next,
                    next.map(|t| self.show.turn_names(&t)).unwrap_or_default(),
                ),
                intro: self.player.position() < LABELS_SECS,
            };
        }
        if let Some(run) = self.pick.as_ref().filter(|_| self.playing.is_none()) {
            return ScreenView::Pick {
                spin: run.spin.clone(),
                t: self.pick_t(run),
                heading: run.heading.clone(),
                picked: run.picked.clone(),
                result: run.result.clone(),
            };
        }
        if let Some(c) = self.card.as_ref().filter(|_| self.playing.is_none()) {
            return ScreenView::Cheers {
                singer: c.name.clone(),
                song: c.song.clone(),
                tally: self.tally,
                phones: self.phones.logic.phones_here(),
            };
        }
        // Loading the current song, or between songs: who's up.
        let (entry, singer, who) = match self.show.current() {
            Some(c) if self.playing.is_some() => (
                Some(&c.entry),
                self.show.current_names(),
                [Some(c.singer), c.partner],
            ),
            _ => match self.show.next() {
                Some(t) => {
                    let e = self.show.entry(t.entry);
                    let partner = e.and_then(|e| self.show.partner(e));
                    (e, self.show.turn_names(&t), [Some(t.singer), partner])
                }
                None => (None, String::new(), [None, None]),
            },
        };
        match entry {
            Some(e) if !singer.is_empty() => ScreenView::UpNext {
                cheers: self.cheers_for(&who.into_iter().flatten().collect::<Vec<_>>()),
                singer,
                photos: self.up_next_photos.clone(),
                title: e.song.title.clone(),
                artist: e.song.artist.clone(),
                starts_at: self.countdown,
            },
            _ => ScreenView::Idle {
                next: self.idle_names(),
                music: self.player.music_title().map(str::to_string),
            },
        }
    }

    pub(super) fn idle_names(&self) -> Vec<String> {
        let mut seen = Vec::new();
        let mut names = Vec::new();
        for t in self.show.upcoming() {
            if !seen.contains(&t.singer) {
                seen.push(t.singer);
                names.push(self.show.turn_names(&t));
            }
        }
        names
    }

    /// Tells the singer screen what to show, takes the song's newest
    /// picture, and acts on what happened in the screen's window. Every
    /// time the logic runs, even with the main window covered. Returns the
    /// shortcuts pressed in that window.
    fn update_screen(&mut self, ctx: &egui::Context) -> Vec<Shortcut> {
        let view = self.screen_view();
        let codes = self.owned_codes();
        self.backdrop
            .update(ctx, self.data_dir.as_deref(), self.look.picture);
        self.collage
            .update(ctx, self.data_dir.as_deref(), &mut self.look.pictures);
        let look = self.owned_look();
        let names = self.idle_names();
        let line = self.look.line(&names);
        let ticker = self.look.ticker(&names, self.phones.room.is_some());
        let events = {
            let mut st = self.screen.state();
            st.pump(ctx);
            let changed = st.view != view
                || st.codes != codes
                || st.look != look
                || st.line != line
                || st.ticker != ticker;
            st.view = view;
            st.codes = codes;
            st.look = look;
            st.line = line;
            st.ticker = ticker;
            let recording = self.prefs.record.on_screen && self.recorder.take_key().is_some();
            if st.recording != recording {
                st.recording = recording;
                if self.screen_open {
                    ctx.request_repaint_of(egui::ViewportId::from_hash_of(SCREEN_ID));
                }
            }
            st.chrome.fullscreen = self.fullscreen;
            if changed && self.screen_open {
                ctx.request_repaint_of(egui::ViewportId::from_hash_of(SCREEN_ID));
            }
            std::mem::take(&mut st.chrome.events)
        };
        if !self.screen_open {
            return Vec::new();
        }
        if let Some(p) = events.moved_to {
            let old = self.prefs.screen_pos;
            if old.is_none_or(|[x, y]| (x - p[0]).abs() > 1.0 || (y - p[1]).abs() > 1.0) {
                self.prefs.screen_pos = Some(p);
            }
        }
        // The Mac's green button, or the system: go along with it, so the
        // button, Esc and a double-click do the right thing next.
        let full = really_full(self.fullscreen, self.fullscreen_set, events.is_full);
        if full != self.fullscreen {
            self.fullscreen = full;
            self.screen.state().chrome.fullscreen = full;
        }
        if events.close {
            self.screen_open = false;
            self.fullscreen = false;
            self.screen_opened_at = None;
            self.screen.state().chrome.fullscreen = false;
        } else if events.toggle_full {
            self.set_fullscreen(ctx, !self.fullscreen);
        } else if events.exit_full && self.fullscreen {
            self.set_fullscreen(ctx, false);
        }
        events.shortcuts
    }

    /// The singer screen (for the preview in the main window).
    fn draw_screen(&self, painter: &egui::Painter, rect: egui::Rect) {
        self.screen.state().draw(painter.ctx(), painter, rect);
    }

    /// The QR codes for the singer screen: the Wi-Fi and the phone room
    /// (if a room is open and they're meant to show), then the host's own
    /// request page.
    pub(super) fn owned_codes(&self) -> OwnedCodes {
        let look = self.phone_prefs.qr.clamped();
        let room = self
            .qr
            .as_ref()
            .filter(|_| self.phone_prefs.qr_on_screen && self.phones.is_open())
            .map(|(_, t)| t);
        let mut cards = Vec::new();
        if let Some(room) = room {
            // The room's code first: it gets the chosen corner. The Wi-Fi
            // code takes the next one; their numbers say which comes first.
            match self.wifi_qr.as_ref() {
                Some((_, wifi)) => {
                    cards.push((room.clone(), "2. Sign up".to_string()));
                    cards.push((wifi.clone(), "1. Join the Wi-Fi".to_string()));
                }
                None => cards.push((room.clone(), "Scan to sign up".to_string())),
            }
        }
        if let Some((_, t)) = &self.ask_qr {
            let caption = self.phone_prefs.ask_link_caption.trim();
            let caption = if caption.is_empty() {
                super::settings::DEFAULT_ASK_CAPTION
            } else {
                caption
            };
            cards.push((t.clone(), caption.to_string()));
        }
        if let Some((_, t)) = &self.tip_qr {
            cards.push((t.clone(), self.phone_prefs.tip_caption()));
        }
        OwnedCodes {
            cards,
            room_open: room.is_some(),
            size_pct: look.size_pct,
            brightness_pct: look.brightness_pct,
            corner: screen_corner(look.corner, std::time::SystemTime::now()),
            during_songs: look.during_songs,
            color: look.color.rgb(),
        }
    }

    /// The singer screen's own window. It draws by itself (see
    /// `screen_window.rs`); this keeps it open while it should be.
    fn singer_screen(&mut self, ctx: &egui::Context) {
        let id = egui::ViewportId::from_hash_of(SCREEN_ID);
        let mut builder = egui::ViewportBuilder::default()
            .with_title("Abyssal - Singer screen")
            .with_inner_size([960.0, 540.0])
            .with_min_inner_size([320.0, 180.0])
            .with_fullscreen(self.fullscreen);
        let start = *self.screen_opened_at.get_or_insert(self.prefs.screen_pos);
        if let Some([x, y]) = start {
            builder = builder.with_position([x, y]);
        }
        let share = self.screen.clone();
        ctx.show_viewport_deferred(id, builder, move |ui, class| share.window_ui(ui, class));
    }

    fn set_fullscreen(&mut self, ctx: &egui::Context, on: bool) {
        self.fullscreen = on;
        self.fullscreen_set = Some(Instant::now());
        {
            let mut st = self.screen.state();
            st.chrome.hint_until = None;
            st.chrome.fullscreen = on;
        }
        ctx.send_viewport_cmd_to(
            egui::ViewportId::from_hash_of(SCREEN_ID),
            egui::ViewportCommand::Fullscreen(on),
        );
    }

    // ---- operator controls ------------------------------------------------

    /// The transport bar: what's playing and the buttons to run it.
    pub fn transport_ui(&mut self, ui: &mut egui::Ui, index: &Arc<LibraryIndex>) {
        ui.horizontal(|ui| {
            // Live preview of the singer screen.
            let (rect, resp) =
                ui.allocate_exact_size(egui::vec2(160.0, 90.0), egui::Sense::click());
            self.draw_screen(ui.painter(), rect);
            if resp
                .on_hover_text("What the singer screen shows. Click to open the singer screen.")
                .clicked()
            {
                self.screen_open = true;
            }
            ui.vertical(|ui| {
                self.now_line(ui, index);
                self.controls(ui, index);
                ui.horizontal(|ui| self.music_row(ui));
                if self.skip_pending() {
                    ui.colored_label(
                        Color32::from_rgb(230, 160, 60),
                        "⏭ Press N again to end this song and go to the next singer.",
                    );
                    ui.ctx().request_repaint_after(Duration::from_millis(200));
                }
                if let Some((msg, warn)) = &self.message {
                    let mut clear = false;
                    ui.horizontal(|ui| {
                        if *warn {
                            ui.colored_label(Color32::from_rgb(230, 160, 60), format!("⚠ {msg}"));
                        } else {
                            ui.label(RichText::new(msg).weak());
                        }
                        clear = ui.small_button("✖").clicked();
                    });
                    if clear {
                        self.message = None;
                    }
                }
            });
        });
    }

    /// Key and tempo buttons for the song playing. Changes are remembered
    /// for this singer and song.
    /// The quick auto-advance on/off switch, always on the transport bar,
    /// so the operator can hold the next singer for an announcement.
    fn auto_advance_switch(&mut self, ui: &mut egui::Ui) {
        let o = &mut self.show.options;
        let mut on = o.auto_advance_secs.is_some();
        let hover = format!(
            "On: when a song ends and someone's up, {}. When someone is up while nothing plays \
             (the start of the night, or after the line ran out), the singer screen counts down \
             {} seconds first. Off: you start each singer, for a break or an announcement. Both \
             times are in ⚙ Rotation.",
            if o.intro_secs > 0 {
                format!(
                    "the singer screen shows who's up and their song for {} seconds, then it starts",
                    o.intro_secs
                )
            } else {
                "their song starts straight away".to_string()
            },
            o.auto_advance_delay
        );
        if ui
            .toggle_value(&mut on, "⏭ Auto")
            .on_hover_text(hover)
            .changed()
        {
            if on {
                o.auto_advance_secs = Some(o.auto_advance_delay);
                self.hold = None;
            } else {
                o.auto_advance_secs = None;
                self.countdown = None;
            }
        }
    }

    fn key_tempo_ui(&mut self, ui: &mut egui::Ui) {
        use super::keyshift::{MAX_KEY, MAX_TEMPO, MIN_TEMPO, TEMPO_STEP};
        let Some(c) = self.show.current() else { return };
        // The singer's note from their phone ("key down 2"), by the
        // controls it's usually about.
        if let Some(note) = c.entry.note.clone() {
            note_label(ui, &note);
        }
        let mut adj = self.player.adjust();
        let before = adj;
        let small = |ui: &mut egui::Ui, text: &str, enabled: bool| {
            ui.add_enabled(enabled, egui::Button::new(text).small())
                .clicked()
        };
        ui.label("Key").on_hover_text(
            "Moves the song up or down in semitones, at the same speed. Remembered for \
             this singer and song. (− and + on the keyboard)",
        );
        if small(ui, "−", adj.key > -MAX_KEY) {
            adj.key -= 1;
        }
        ui.label(RichText::new(adj.key_label()).monospace());
        if small(ui, "+", adj.key < MAX_KEY) {
            adj.key += 1;
        }
        ui.label("Tempo").on_hover_text(
            "Plays the song faster or slower, in the same key. Remembered for this singer \
             and song.",
        );
        if small(ui, "−", adj.tempo > MIN_TEMPO) {
            adj.tempo -= TEMPO_STEP;
        }
        ui.label(RichText::new(format!("{}%", adj.tempo)).monospace());
        if small(ui, "+", adj.tempo < MAX_TEMPO) {
            adj.tempo += TEMPO_STEP;
        }
        if !adj.is_none()
            && ui
                .small_button("↺")
                .on_hover_text("Back to the original key and tempo.")
                .clicked()
        {
            adj = Default::default();
        }
        if self.player.is_shifting() {
            ui.spinner().on_hover_text(
                "Working out the new key or tempo. The song carries on meanwhile and \
                 switches over at the same point.",
            );
        }
        if adj != before {
            self.set_adjust(adj);
        }
    }

    /// Plays the current song in this key and tempo, and remembers it for
    /// its singer.
    fn set_adjust(&mut self, adj: super::keyshift::Adjust) {
        let Some(c) = self.show.current() else { return };
        let (singer, song) = (c.singer, c.entry.song.id.clone());
        let adj = adj.clamped();
        self.player.set_adjust(adj);
        self.show.set_adjust(singer, &song, adj);
    }

    /// Turns the song playing up or down, next to the main volume.
    fn song_volume_ui(&mut self, ui: &mut egui::Ui) {
        use super::loudness::MAX_SONG_DB;
        let before = self.player.song_db();
        let mut db = before;
        let mut tip = "Turns this song alone up or down. Remembered for this song, whoever sings \
                       it, tonight and after."
            .to_string();
        if let Some(l) = self.player.leveling().filter(|_| !self.karaoke_loading()) {
            tip.push_str("\n\n");
            tip.push_str(&leveling_text("song", l));
            if self.player.is_softened() {
                tip.push_str(" Its loudest moments are softened so they don't distort.");
            }
        }
        ui.label("This song").on_hover_text(tip);
        let small = |ui: &mut egui::Ui, text: &str, enabled: bool| {
            ui.add_enabled(enabled, egui::Button::new(text).small())
                .clicked()
        };
        if small(ui, "−", db > -MAX_SONG_DB) {
            db -= 1;
        }
        let sign = match db {
            0 => "",
            1.. => "+",
            _ => "−",
        };
        ui.label(RichText::new(format!("{sign}{} dB", db.abs())).monospace());
        if small(ui, "+", db < MAX_SONG_DB) {
            db += 1;
        }
        if db != 0
            && ui
                .small_button("↺")
                .on_hover_text("Back to this song's normal volume.")
                .clicked()
        {
            db = 0;
        }
        if db != before {
            self.set_song_db(db);
        }
    }

    /// Plays the current song this much louder or quieter, and remembers
    /// it for the song.
    fn set_song_db(&mut self, db: i8) {
        self.player.set_song_db(db);
        if let Some(n) = self.song_number {
            if let Err(e) = self.volumes.set(n, db) {
                self.warn(format!("Couldn't save this song's volume: {e}"));
            }
        }
    }

    /// Keyboard shortcuts on the Host screen: not while a box is being
    /// typed in, a menu is open or a question is waiting for an answer.
    pub fn keyboard(&mut self, ctx: &egui::Context, index: &LibraryIndex) {
        if ctx.egui_wants_keyboard_input()
            || egui::Popup::is_any_open(ctx)
            || self.rename.is_some()
            || self.new_singer.is_some()
            || self.confirm_new_night
        {
            self.keys.reset();
            return;
        }
        let now = Instant::now();
        for key in ctx.input(|i| self.keys.pressed(&i.events, now)) {
            self.shortcut(key, index);
        }
        if self.keys.typing(now) {
            self.skip_asked = None;
        }
    }

    fn shortcut(&mut self, key: Shortcut, index: &LibraryIndex) {
        // The tap-along test uses Space itself.
        if self.tap_test_running() {
            return;
        }
        if let Shortcut::Pad(n) = key {
            if let Some(id) = self.board.on_key(n).map(|p| p.id) {
                self.pad_press(id);
            }
            return;
        }
        if key == Shortcut::NextSinger {
            match self.show.current().map(|c| c.entry.id) {
                // Someone's singing: a stray N mustn't cut them off.
                Some(entry) if !self.skip_pending() => {
                    self.skip_asked = Some((entry, Instant::now()));
                }
                Some(_) => self.start_next(index),
                None if self.show.next().is_some() => self.start_next(index),
                None => {}
            }
            return;
        }
        if self.show.current().is_none() || self.playing.is_none() {
            return;
        }
        let mut adj = self.player.adjust();
        match key {
            Shortcut::KeyDown | Shortcut::KeyUp => {
                adj.key += if key == Shortcut::KeyUp { 1 } else { -1 };
                self.set_adjust(adj);
            }
            // The rest need the song to have started.
            _ if self.karaoke_loading() => {}
            Shortcut::PlayPause if self.player.is_paused() => self.player.resume(),
            Shortcut::PlayPause => self.player.pause(),
            Shortcut::Back => self
                .player
                .seek(self.player.position() - shortcuts::JUMP_SECS),
            Shortcut::Ahead => {
                // Near the end it would end the song: that's what N is for.
                let to = self.player.position() + shortcuts::JUMP_SECS;
                if to < self.player.duration() {
                    self.player.seek(to);
                }
            }
            // (Handled above.)
            Shortcut::NextSinger | Shortcut::Pad(_) => {}
        }
    }

    /// N was pressed once during this song, a moment ago.
    fn skip_pending(&self) -> bool {
        let now = self.show.current().map(|c| c.entry.id);
        self.skip_asked
            .is_some_and(|(entry, at)| Some(entry) == now && at.elapsed() < SKIP_WAIT)
    }

    fn now_line(&mut self, ui: &mut egui::Ui, index: &Arc<LibraryIndex>) {
        let Some(c) = self.show.current() else {
            match self.show.next() {
                Some(t) => {
                    let who = self.show.turn_names(&t);
                    let e = self.show.entry(t.entry);
                    let mut what = e
                        .map(|e| format!("{} ({})", e.song.title, e.song.artist))
                        .unwrap_or_default();
                    if let Some(n) = e.and_then(|e| e.note.as_deref()) {
                        what.push_str(&format!(" · 📝 {n}"));
                    }
                    match self.countdown {
                        Some(at) => ui.label(format!(
                            "Up next: {who} - {what} · starting in {} s",
                            at.saturating_duration_since(Instant::now()).as_secs() + 1
                        )),
                        None => ui.label(format!("Up next: {who} - {what}")),
                    };
                }
                None if self.show.style == Style::Manual && !self.show.upcoming().is_empty() => {
                    ui.label("Manual rotation: pick a song with \"Play next\" or \"Start now\".");
                }
                None => {
                    ui.label(
                        RichText::new("Nothing queued. Add a singer and a song on the right.")
                            .weak(),
                    );
                }
            }
            return;
        };
        let who = self.show.current_names();
        let what = format!("{} ({})", c.entry.song.title, c.entry.song.artist);
        if self.playing.is_none() {
            // The app closed (or crashed) mid-song.
            ui.label(format!("{who} was singing {what} when Host mode closed."));
            let mut again = false;
            let mut done = false;
            ui.horizontal(|ui| {
                again = ui.button("▶ Play it again").clicked();
                done = ui.button("✔ Mark as done").clicked();
            });
            if again {
                self.play_current(index);
            } else if done {
                self.show.finish_current(true);
            }
            return;
        }
        if self.karaoke_loading() {
            ui.label(format!("Loading {what} for {who}…"));
            return;
        }
        ui.label(RichText::new(format!("🎤 {who}: {what}")).strong());
    }

    /// The player's controls, in one row, or two in a window too narrow for
    /// that (going by their width last time they were drawn).
    fn controls(&mut self, ui: &mut egui::Ui, index: &Arc<LibraryIndex>) {
        // A separator and the space around it, rounded up so that a width
        // in between doesn't flip back and forth.
        const BETWEEN: f32 = 26.0;
        if self.controls_width <= ui.available_width() {
            let row = ui.horizontal(|ui| {
                self.buttons(ui, index);
                ui.separator();
                self.sound_and_screen(ui);
            });
            self.controls_width = row.response.rect.width();
        } else {
            let a = ui.horizontal(|ui| self.buttons(ui, index));
            let b = ui.horizontal(|ui| self.sound_and_screen(ui));
            self.controls_width = a.response.rect.width() + b.response.rect.width() + BETWEEN;
        }
    }

    fn buttons(&mut self, ui: &mut egui::Ui, index: &Arc<LibraryIndex>) {
        let singing = self.show.current().is_some() && self.playing.is_some();
        if singing {
            if self.player.is_paused() {
                if ui.button("▶ Resume").on_hover_text("Space").clicked() {
                    self.player.resume();
                }
            } else if ui.button("⏸ Pause").on_hover_text("Space").clicked() {
                self.player.pause();
            }
            if ui
                .button("⏹ Stop")
                .on_hover_text("Stop this song. The next singer waits until you start them.")
                .clicked()
            {
                self.stop();
            }
            if ui
                .button("⏭ Next singer")
                .on_hover_text("End this song and start the next singer now. (N, twice)")
                .clicked()
            {
                self.start_next(index);
            }
            if ui
                .button("↩ Put back")
                .on_hover_text("Wrong song? Stops it and puts it back at the front of the singer's queue, as if it never started.")
                .clicked()
            {
                self.put_back();
            }
            let dur = self.player.duration();
            // While the mouse is down on the bar the song keeps playing and
            // the bar follows the mouse; letting go jumps there.
            let mut pos = self.scrub.unwrap_or_else(|| self.player.position());
            ui.label(fmt_time(pos));
            let r = ui.add(
                egui::Slider::new(&mut pos, 0.0..=dur.max(0.1))
                    .show_value(false)
                    .trailing_fill(true),
            );
            if r.is_pointer_button_down_on() {
                self.scrub = Some(pos);
            } else if r.clicked() || r.drag_stopped() {
                self.scrub = None;
                self.player.seek(pos);
            } else if let Some(t) = self.scrub.take() {
                self.player.seek(t);
            }
            ui.label(fmt_time(dur));
            ui.separator();
            self.key_tempo_ui(ui);
        } else if self.show.current().is_none() {
            let can = self.show.next().is_some();
            if ui
                .add_enabled(
                    can,
                    egui::Button::new(RichText::new("▶ Start next singer").strong()),
                )
                .on_hover_text("N")
                .clicked()
            {
                self.start_next(index);
            }
            if self.countdown.is_some()
                && ui
                    .button("Wait")
                    .on_hover_text("Cancel the countdown.")
                    .clicked()
            {
                self.countdown = None;
                self.hold_next();
            }
        }
        self.auto_advance_switch(ui);
    }

    /// The volumes, and the singer screen's buttons.
    fn sound_and_screen(&mut self, ui: &mut egui::Ui) {
        let singing = self.show.current().is_some() && self.playing.is_some();
        let mut vol = self.player.volume();
        ui.label("🔊");
        if ui
            .add(egui::Slider::new(&mut vol, 0.0..=1.5).show_value(false))
            .on_hover_text(format!("Volume {:.0}%", vol * 100.0))
            .changed()
        {
            self.player.set_volume(vol);
            self.prefs.volume = vol;
        }
        if singing {
            self.song_volume_ui(ui);
        }
        ui.separator();
        let label = if self.screen_open {
            "📺 Close singer screen"
        } else {
            "📺 Singer screen"
        };
        if ui
            .button(label)
            .on_hover_text(format!(
                "The window for the TV or projector. Drag it onto the TV, then make it fullscreen \
                 (double-click it, or {}; Esc leaves fullscreen).",
                super::shortcuts::FULLSCREEN_KEY
            ))
            .clicked()
        {
            self.screen_open = !self.screen_open;
            if !self.screen_open {
                self.fullscreen = false;
            }
        }
        let ctx = ui.ctx().clone();
        if self.look.audience.on {
            let audience_label = if self.audience_win.open {
                "👥 Close audience screen"
            } else {
                "👥 Audience screen"
            };
            if ui
                .button(audience_label)
                .on_hover_text(
                    "A second window for a TV the room watches: who's singing and what, who's \
                     next and how long until they're up, and the codes to sign up. Its own \
                     settings are in ⚙ Host settings, on the 👥 Audience screen tab.",
                )
                .clicked()
            {
                if self.audience_win.open {
                    self.audience_win.close(&self.audience);
                } else {
                    self.audience_win.open = true;
                }
            }
        }
        let full_label = if self.screen_open && self.fullscreen {
            "Leave fullscreen"
        } else {
            "⛶ Fullscreen"
        };
        if ui
            .button(full_label)
            .on_hover_text(
                "The singer screen, fullscreen, on the monitor it was last on (open it and drag \
                 it onto the TV once; it remembers). Esc or a double-click on it leaves fullscreen.",
            )
            .clicked()
        {
            if self.screen_open {
                self.set_fullscreen(&ctx, !self.fullscreen);
            } else {
                self.screen_open = true;
                self.fullscreen = true;
                self.fullscreen_set = Some(Instant::now());
            }
        }
        self.recording_transport(ui);
    }

    /// The background-music row of the transport bar: on/off, volume,
    /// what's playing, skip.
    fn music_row(&mut self, ui: &mut egui::Ui) {
        let p = &mut self.music_prefs;
        let label = if p.enabled {
            "🎵 Music on"
        } else {
            "🎵 Music off"
        };
        if ui
            .selectable_label(p.enabled, label)
            .on_hover_text(
                "Background music between singers, from your music folders (⚙ Host settings).",
            )
            .clicked()
        {
            p.enabled = !p.enabled;
        }
        if !p.enabled {
            return;
        }
        if p.source == MusicSource::OtherApp {
            self.other_row(ui);
            return;
        }
        if p.folders.is_empty() {
            ui.label(RichText::new("No music folder yet - add one in ⚙ Host settings.").weak());
            return;
        }
        let mut vol = p.volume;
        if ui
            .add(egui::Slider::new(&mut vol, 0.0..=MAX_MUSIC_VOLUME).show_value(false))
            .on_hover_text(format!(
                "Music volume {:.0}%{}",
                vol * 100.0,
                if self.prefs.level_songs {
                    " (100%: as loud as the karaoke songs)"
                } else {
                    ""
                }
            ))
            .changed()
        {
            p.volume = vol;
        }
        match self.player.music_title() {
            Some(t) => {
                let t = t.to_string();
                if ui
                    .small_button("⏭")
                    .on_hover_text("Skip to another track")
                    .clicked()
                {
                    self.music_skip();
                }
                let r = ui.add(egui::Label::new(RichText::new(t).weak()).truncate());
                if let Some(l) = self.player.music_leveling() {
                    r.on_hover_text(leveling_text("track", l));
                }
            }
            None if self.playing.is_some() => {
                ui.label(RichText::new("Waits while someone sings").weak());
            }
            None => {
                ui.label(RichText::new("Starts when nobody's singing").weak());
            }
        }
    }

    /// The music row when the host's own music app is the source.
    fn other_row(&mut self, ui: &mut egui::Ui) {
        let Some(o) = &self.other else { return };
        let st = o.status();
        let playing: Vec<&str> = st
            .apps
            .iter()
            .filter(|a| a.playing)
            .map(|a| a.name.as_str())
            .collect();
        if !playing.is_empty() {
            if ui
                .small_button("⏭")
                .on_hover_text("Next track in your music app")
                .clicked()
            {
                o.next();
            }
            ui.label(RichText::new(format!("{} playing", playing.join(", "))).weak());
        } else if self.other_to_resume || !st.paused_by_us.is_empty() {
            let who = if st.paused_by_us.is_empty() {
                "Your music app".to_string()
            } else {
                st.paused_by_us.join(", ")
            };
            let when = if self.playing.is_some() || self.karaoke_loading() {
                "plays again when nobody's up"
            } else {
                "playing again…"
            };
            ui.label(RichText::new(format!("{who} paused - {when}")).weak());
        } else if let Some(pr) = st.problem {
            ui.label(RichText::new(format!("⚠ Media controls unavailable: {pr}")).weak());
        } else if cfg!(target_os = "macos") && st.apps.is_empty() {
            ui.label(RichText::new(NO_APP_NOTE).weak());
        } else {
            ui.label(
                RichText::new("Press play in your music app - it's paused for each singer").weak(),
            );
        }
    }

    /// The tap-along test's clicks are playing.
    fn tap_test_running(&self) -> bool {
        matches!(&self.tap_test, Some((t, _)) if t.outcome.is_none())
    }

    /// Ends the tap-along test when a song starts, its settings tab is
    /// closed, or its clicks run out.
    fn tap_test_tick(&mut self) {
        let Some((test, seen)) = &mut self.tap_test else {
            return;
        };
        if self.playing.is_some() || seen.elapsed() > Duration::from_secs(1) {
            self.tap_test = None;
            self.player.clicks_stop();
        } else if test.outcome.is_none() && self.player.clicks_position().is_none() {
            test.outcome = Some(Outcome::TooFew);
        }
    }

    /// The tap-along test, under the screen delay. Returns true if it
    /// changed the delay.
    fn tap_test_ui(&mut self, ui: &mut egui::Ui) -> bool {
        let mut start = false;
        let mut stop = false;
        let mut use_delay = None;
        let song = self.playing.is_some();
        let other = self.other_playing();
        match &mut self.tap_test {
            None => {
                let why = if song {
                    "Not while a song is on: it plays clicks through the speakers."
                } else {
                    "Pause your music app first: it plays clicks to tap along to."
                };
                start = ui
                    .add_enabled(!song && !other, egui::Button::new("👆 Tap-along test"))
                    .on_hover_text(
                        "Plays a steady click through the speakers. Tap along and it works out \
                         the delay for you.",
                    )
                    .on_disabled_hover_text(why)
                    .clicked();
            }
            Some((test, seen)) if test.outcome.is_none() => {
                *seen = Instant::now();
                // Space is a tap here, and mustn't also press a button.
                let space = ui.input_mut(|i| {
                    let mut pressed = false;
                    i.events.retain(|e| match e {
                        egui::Event::Key {
                            key: egui::Key::Space,
                            pressed: down,
                            repeat,
                            ..
                        } => {
                            pressed |= *down && !*repeat;
                            false
                        }
                        _ => true,
                    });
                    pressed
                });
                ui.label("Tap exactly when you hear each click: the Space bar, or this button.");
                let pad = ui.add_sized(
                    [280.0, 56.0],
                    egui::Button::new(
                        RichText::new(format!("👆 Tap  ({} of {TAPS})", test.taps())).size(20.0),
                    ),
                );
                // When the mouse goes down, not when it's let go.
                let click =
                    pad.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed());
                if space || click {
                    if let Some(pos) = self.player.clicks_position() {
                        test.tap(pos);
                    }
                }
                stop = ui.button("Cancel").clicked();
                // Taps are timed by the frame they arrive in.
                ui.ctx().request_repaint();
            }
            Some((test, seen)) => {
                *seen = Instant::now();
                ui.ctx().request_repaint_after(Duration::from_millis(300));
                let text = match test.outcome {
                    Some(Outcome::Delay(0)) => {
                        "Your speakers are on time: no delay needed.".to_string()
                    }
                    Some(Outcome::Delay(ms)) => {
                        format!("Your speakers are about {ms} ms late.")
                    }
                    Some(Outcome::TooLate) => format!(
                        "Your taps were more than {} ms late. Try again, right on the clicks.",
                        super::settings::MAX_SCREEN_DELAY_MS
                    ),
                    Some(Outcome::Uneven) => {
                        "Your taps were too uneven to tell. Try again.".to_string()
                    }
                    _ => "The clicks ended before there were enough taps. Try again.".to_string(),
                };
                ui.label(RichText::new(text).strong());
                ui.horizontal(|ui| {
                    if let Some(Outcome::Delay(ms)) = test.outcome {
                        if ui.button(format!("Use {ms} ms")).clicked() {
                            use_delay = Some(ms);
                        }
                    }
                    start = ui
                        .add_enabled(!other, egui::Button::new("Try again"))
                        .clicked();
                    stop = ui.button("Close").clicked();
                });
            }
        }
        if self
            .tap_test
            .as_ref()
            .is_some_and(|(t, _)| t.outcome.is_some())
        {
            self.player.clicks_stop();
        }
        if start {
            match self.player.clicks_start() {
                Ok(()) => self.tap_test = Some((TapTest::default(), Instant::now())),
                Err(e) => {
                    self.tap_test = None;
                    self.warn(e);
                }
            }
        }
        if let Some(ms) = use_delay {
            self.prefs.set_screen_delay(ms);
            self.player.set_screen_delay(ms);
        }
        if stop || use_delay.is_some() {
            self.tap_test = None;
            self.player.clicks_stop();
        }
        use_delay.is_some()
    }

    /// The Playback tab of the Host settings window. Returns true if a
    /// setting changed (to save).
    pub fn playback_settings(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        ui.strong("Sound output");
        let devices = self
            .devices
            .get_or_insert_with(player::output_devices)
            .clone();
        let mut device_changed = false;
        if ui
            .radio(self.prefs.device.is_none(), "System default")
            .clicked()
        {
            self.prefs.device = None;
            device_changed = true;
        }
        for d in &devices {
            if ui
                .radio(self.prefs.device.as_deref() == Some(d.as_str()), d)
                .clicked()
            {
                self.prefs.device = Some(d.clone());
                device_changed = true;
            }
        }
        if ui.button("🔄 Look for devices again").clicked() {
            self.devices = None;
        }
        if device_changed {
            changed = true;
            self.tap_test = None;
            // Each output has its own screen delay.
            self.player.set_screen_delay(self.prefs.screen_delay());
            if let Err(e) = self.player.set_device(self.prefs.device.clone()) {
                self.warn(e);
            }
        }
        ui.add_space(8.0);
        ui.strong("Background music output");
        let mut music_device_changed = false;
        if ui
            .radio(self.prefs.music_device.is_none(), "The same as the songs")
            .clicked()
        {
            self.prefs.music_device = None;
            music_device_changed = true;
        }
        for d in &devices {
            if ui
                .radio(self.prefs.music_device.as_deref() == Some(d.as_str()), d)
                .clicked()
            {
                self.prefs.music_device = Some(d.clone());
                music_device_changed = true;
            }
        }
        if music_device_changed {
            self.player
                .set_music_device(self.prefs.music_device.clone());
            changed = true;
        }
        ui.label(
            RichText::new(
                "With a mixer: send the music to another output (a second sound card, or \
                 the other outputs of a USB audio interface) and plug that into its own \
                 mixer channel, so it has a fader of its own. Only for music from your \
                 folders: Spotify and other apps choose their own output.",
            )
            .weak(),
        );
        ui.add_space(8.0);
        ui.strong("Stereo or mono");
        let mono_before = self.prefs.mono;
        ui.radio_value(
            &mut self.prefs.mono,
            false,
            "Stereo: left and right as the song has them",
        );
        ui.radio_value(
            &mut self.prefs.mono,
            true,
            "Mono: the same sound from both sides",
        );
        if self.prefs.mono != mono_before {
            self.player.set_mono(self.prefs.mono);
            changed = true;
        }
        ui.label(
            RichText::new(
                "Stereo for a pair of speakers. Mono for one speaker, or a mixer channel \
                 that takes one side only: nothing played on just one side of a song is lost.",
            )
            .weak(),
        );
        ui.add_space(8.0);
        ui.strong("Screen delay");
        let mut delay = self.prefs.screen_delay();
        ui.horizontal(|ui| {
            let slider = egui::Slider::new(&mut delay, 0..=super::settings::MAX_SCREEN_DELAY_MS)
                .step_by(10.0)
                .suffix(" ms");
            let mut moved = ui.add(slider).changed();
            if ui
                .add_enabled(delay != 0, egui::Button::new("No delay"))
                .clicked()
            {
                delay = 0;
                moved = true;
            }
            if moved {
                self.prefs.set_screen_delay(delay);
                self.player.set_screen_delay(delay);
                changed = true;
            }
        });
        ui.label(
            RichText::new(
                "For Bluetooth speakers, which play a little late (often 150-250 ms): if the \
                 lyrics run ahead of the music, play a song and raise this until they match. \
                 If the lyrics are late, lower it. Remembered for the sound output chosen above.",
            )
            .weak(),
        );
        changed |= self.tap_test_ui(ui);
        ui.add_space(8.0);
        ui.strong("Volume leveling");
        if ui
            .checkbox(
                &mut self.prefs.level_songs,
                "Play every song about equally loud, and background music to match",
            )
            .changed()
        {
            self.player.set_leveling(self.prefs.level_songs);
            changed = true;
        }
        if ui
            .checkbox(
                &mut self.prefs.soften_peaks,
                "Soften the loudest moments of quiet songs, so they get as loud as the rest",
            )
            .on_hover_text(
                "Some quiet songs have a few loud moments that would distort if the song were \
                 turned up. This eases just those down. Other songs aren't changed, and your \
                 files never are.",
            )
            .changed()
        {
            self.player.set_softening(self.prefs.soften_peaks);
            changed = true;
        }
        ui.label(
            RichText::new(
                "Turns loud songs down and quiet ones up, without distorting them. \
                 If songs sound too quiet next to the microphones, turn up the computer's \
                 channel on your mixer, not the main volume (that turns the microphones up too). \
                 Background music here means your music folders, not Spotify or a browser. To \
                 change one song by ear, use \"This song\" next to the volume while it plays.",
            )
            .weak(),
        );
        ui.add_space(8.0);
        changed |= self.tone_settings(ui);
        ui.add_space(8.0);
        ui.strong("When you stop a song");
        ui.horizontal(|ui| {
            ui.label("Fade out over");
            changed |= ui
                .add(
                    egui::Slider::new(
                        &mut self.prefs.stop_fade_secs,
                        0.0..=super::settings::MAX_STOP_FADE_SECS,
                    )
                    .step_by(0.5)
                    .suffix(" s"),
                )
                .changed();
        });
        ui.label(
            RichText::new(
                "For Stop, Next singer and Put back. The next song starts when the last one has \
                 faded. 0: it cuts off at once.",
            )
            .weak(),
        );
        ui.add_space(8.0);
        ui.strong("Video quality");
        for (h, label) in [
            (720u32, "720p (lighter on older computers)"),
            (1080, "1080p"),
        ] {
            if ui.radio(self.prefs.video_height == h, label).clicked() {
                self.prefs.video_height = h;
                self.player.set_video_height(h as usize);
                changed = true;
            }
        }
        changed
    }

    /// The songs' bass, middle and treble. Returns true if they changed.
    fn tone_settings(&mut self, ui: &mut egui::Ui) -> bool {
        use super::sound::MAX_TONE_DB;
        let before = self.prefs.tone;
        let tone = &mut self.prefs.tone;
        ui.strong("Songs' tone");
        ui.checkbox(&mut tone.on, "Bass, middle and treble for the songs");
        ui.add_enabled_ui(tone.on, |ui| {
            egui::Grid::new("tone").show(ui, |ui| {
                for (label, v) in [
                    ("Bass", &mut tone.bass),
                    ("Middle", &mut tone.middle),
                    ("Treble", &mut tone.treble),
                ] {
                    ui.label(label);
                    ui.add(egui::Slider::new(v, -MAX_TONE_DB..=MAX_TONE_DB).suffix(" dB"));
                    ui.end_row();
                }
            });
            let flat = tone.bass == 0 && tone.middle == 0 && tone.treble == 0;
            if ui.add_enabled(!flat, egui::Button::new("Flat")).clicked() {
                (tone.bass, tone.middle, tone.treble) = (0, 0, 0);
            }
        });
        ui.label(
            RichText::new(
                "Only the karaoke songs: background music and the microphones stay as they \
                 are. Set it by ear at the venue with a song playing, e.g. less bass in an \
                 echoey room. A mixer's tone knobs on the computer's channel do the same.",
            )
            .weak(),
        );
        let changed = self.prefs.tone != before;
        if changed {
            self.player.set_tone(self.prefs.tone);
        }
        changed
    }

    /// The Background music tab of the Host settings window. Returns true
    /// if a setting changed (to save).
    pub fn music_settings(&mut self, ui: &mut egui::Ui) -> bool {
        let before = self.music_prefs.clone();
        let p = &mut self.music_prefs;
        ui.checkbox(&mut p.enabled, "Play background music between singers");
        ui.label(
            RichText::new(
                "It fades out before each karaoke song and fades back in when nobody's up.",
            )
            .small()
            .weak(),
        );
        ui.add_space(6.0);
        ui.strong("Music from");
        ui.radio_value(&mut p.source, MusicSource::Folders, "My music folders")
            .on_hover_text(
                "Shuffled from folders of music files on this computer or a network share.",
            );
        ui.radio_value(
            &mut p.source,
            MusicSource::OtherApp,
            "My music app (Spotify, Apple Music, a browser…)",
        )
        .on_hover_text(
            "Play music in your own app as usual. Abyssal pauses it through the system's media \
             controls for each singer and presses play again afterwards. No login needed.",
        );
        if p.source == MusicSource::OtherApp {
            ui.label(RichText::new(OTHER_APP_NOTE).small().weak());
            ui.add_space(6.0);
            Self::fade_grid(ui, p, false);
            ui.add_space(6.0);
            ui.label(RichText::new(self.music_status()).weak());
            return self.music_prefs != before;
        }
        ui.add_space(6.0);
        ui.strong("Music folders");
        let mut remove = None;
        for (i, f) in p.folders.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(f.display().to_string());
                if ui
                    .small_button("Remove")
                    .on_hover_text("Stop using this folder. Your files aren't touched.")
                    .clicked()
                {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            p.folders.remove(i);
        }
        if ui.button("➕ Add music folder…").clicked() {
            if let Some(path) = rfd::FileDialog::new()
                .set_title("Choose a folder of music")
                .pick_folder()
            {
                if !p.folders.contains(&path) {
                    p.folders.push(path);
                }
            }
        }
        ui.add_space(6.0);
        Self::fade_grid(ui, p, true);
        ui.add_space(6.0);
        ui.label(RichText::new(self.music_status()).weak());
        let changed = self.music_prefs != before;
        if self.music_prefs.folders != before.folders {
            self.music_folders_changed();
        }
        changed
    }

    fn fade_grid(ui: &mut egui::Ui, p: &mut MusicPrefs, volume: bool) {
        egui::Grid::new("host_music_settings")
            .num_columns(2)
            .show(ui, |ui| {
                if volume {
                    ui.label("Volume");
                    ui.add(egui::Slider::new(&mut p.volume, 0.0..=MAX_MUSIC_VOLUME).show_value(false))
                        .on_hover_text("With volume leveling on (🔈 Playback), 100% is as loud as the karaoke songs.");
                    ui.end_row();
                }
                ui.label("Fade out before a song");
                ui.add(
                    egui::Slider::new(&mut p.fade_out_secs, 0.5..=10.0)
                        .suffix(" s")
                        .step_by(0.5),
                );
                ui.end_row();
                ui.label("Fade in");
                ui.add(
                    egui::Slider::new(&mut p.fade_in_secs, 0.5..=10.0)
                        .suffix(" s")
                        .step_by(0.5),
                );
                ui.end_row();
                ui.label("Wait after a song before music")
                    .on_hover_text("So music doesn't jump in between one singer and the next.");
                ui.add(egui::Slider::new(&mut p.wait_secs, 0..=60).suffix(" s"));
                ui.end_row();
            });
    }

    /// The rotation panel: add singers and songs, see and change the order.
    pub fn rotation_ui(&mut self, ui: &mut egui::Ui, index: &Arc<LibraryIndex>) {
        ui.horizontal(|ui| {
            ui.heading("Singers");
            // Stays open while settings are changed (a plain menu closes
            // on every click).
            egui::containers::menu::MenuButton::new("⚙ Rotation")
                .config(
                    egui::containers::menu::MenuConfig::new()
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside),
                )
                .ui(ui, |ui| self.rotation_menu(ui));
            self.people_win.button(ui);
        });
        ui.label(RichText::new(self.show.style.label()).small().weak())
            .on_hover_text(self.show.style.help());
        self.quick_add_ui(ui, index);
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("host_rotation_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| self.singers_list(ui, index));
        self.dialogs(ui.ctx(), index);
    }

    fn rotation_menu(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Rotation style").strong());
        for st in Style::ALL {
            if ui
                .radio(self.show.style == st, st.label())
                .on_hover_text(st.help())
                .clicked()
            {
                self.show.set_style(st);
            }
        }
        ui.separator();
        let o = &mut self.show.options;
        match self.show.style {
            Style::RoundRobinFairEntry => {
                ui.label("A new singer goes:");
                ui.radio_value(
                    &mut o.newcomer_slot,
                    NewcomerSlot::Next,
                    "Right after the current song",
                );
                ui.radio_value(
                    &mut o.newcomer_slot,
                    NewcomerSlot::AfterOne,
                    "After one more singer",
                );
            }
            Style::RoundRobin => {
                ui.label("A new singer goes:");
                ui.radio_value(&mut o.join_at, JoinAt::End, "At the end of the rotation");
                ui.radio_value(
                    &mut o.join_at,
                    JoinAt::Next,
                    "Right after the current singer",
                );
            }
            _ => {}
        }
        if matches!(
            self.show.style,
            Style::RoundRobinFairEntry | Style::RoundRobin
        ) {
            ui.horizontal(|ui| {
                ui.label("Songs per turn:");
                ui.radio_value(&mut o.songs_per_turn, 1, "1");
                ui.radio_value(&mut o.songs_per_turn, 2, "2");
            });
        }
        ui.horizontal(|ui| {
            let mut limit = o.max_queued.is_some();
            ui.checkbox(&mut limit, "Most songs a singer can queue:");
            let mut n = o.max_queued.unwrap_or(3);
            ui.add_enabled(limit, egui::DragValue::new(&mut n).range(1..=20));
            o.max_queued = limit.then_some(n);
        });
        ui.horizontal(|ui| {
            let mut auto = o.auto_advance_secs.is_some();
            ui.checkbox(
                &mut auto,
                "Start the next singer by itself: after a break, count down",
            )
            .on_hover_text(
                "When someone is up while nothing plays (the first singer of the night, or \
                     the first after the line ran out), the singer screen shows who's up and \
                     counts down this long. Also the ⏭ Auto switch on the Host screen.",
            );
            let mut n = o.auto_advance_delay;
            ui.add_enabled(
                auto,
                egui::DragValue::new(&mut n).range(5..=300).suffix(" s"),
            );
            o.auto_advance_delay = n;
            o.auto_advance_secs = auto.then_some(n);
        });
        ui.add_enabled_ui(o.auto_advance_secs.is_some(), |ui| {
            ui.horizontal(|ui| {
                ui.add_space(24.0);
                ui.label("Between songs, show who's up for");
                ui.add(
                    egui::DragValue::new(&mut o.intro_secs)
                        .range(0..=120)
                        .suffix(" s"),
                )
                .on_hover_text(
                    "When a song ends and someone's up, the singer screen shows their name and \
                         song, counting down, then their song starts (5 seconds to begin with). \
                         0: it starts straight away, with no introduction. Music plays only \
                         when the line runs out.",
                );
            });
        });
        ui.checkbox(
            &mut o.warn_repeats,
            "Warn when a song was already sung tonight",
        );
        ui.checkbox(&mut o.show_waits, "Show about how long each singer waits")
            .on_hover_text("Next to their name in the singer list, only on your own screen.");
        ui.checkbox(
            &mut o.duet_counts_for_both,
            "A duet counts as a song for both singers",
        );
        ui.separator();
        if ui
            .button("🌙 New night…")
            .on_hover_text(
                "Clears all singers, queues and tonight's history. Keeps these settings.",
            )
            .clicked()
        {
            self.confirm_new_night = true;
            ui.close();
        }
    }

    fn quick_add_ui(&mut self, ui: &mut egui::Ui, index: &Arc<LibraryIndex>) {
        let mut add: Option<Option<usize>> = None;
        let known = if self.quick.names.open {
            self.known_names()
        } else {
            Vec::new()
        };
        let song_box = egui::Id::unique("host_quick_song");
        let mut in_song_box = false;
        egui::Grid::new("host_quick_add")
            .num_columns(2)
            .show(ui, |ui| {
                // At the top: the names under the box don't move it.
                ui.vertical(|ui| {
                    ui.add_space(3.0);
                    ui.label("Singer");
                });
                ui.vertical(|ui| {
                    let id = egui::Id::unique("host_quick_singer");
                    let QuickAdd { singer, names, .. } = &mut self.quick;
                    let (_, picked) = name_box(ui, id, singer, names, &known, 200.0);
                    if picked {
                        ui.memory_mut(|m| m.request_focus(song_box));
                    }
                });
                ui.end_row();
                ui.label("Song");
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.quick.song)
                        .id(song_box)
                        .hint_text("Song number or search")
                        .desired_width(200.0),
                );
                in_song_box = r.has_focus();
                if r.gained_focus() {
                    self.quick.names = Suggestions::default();
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    add = Some(None);
                }
                ui.end_row();
            });
        let q = self.quick.song.trim().to_string();
        let key = (index.generation, q.clone());
        if self.quick.key.as_ref() != Some(&key) {
            self.quick.results = if q.is_empty() {
                Vec::new()
            } else {
                let mut r = filter_sort(index, &q, SortCol::Artist, true);
                r.truncate(8);
                r
            };
            self.quick.key = Some(key);
        }
        for (i, &si) in self.quick.results.iter().enumerate() {
            let s = &index.songs[si];
            let text = format!("{}  {} - {}", s.number, s.artist, s.title);
            if ui
                .add(
                    egui::Button::new(RichText::new(text).small())
                        .frame(false)
                        .truncate(),
                )
                .on_hover_text("Queue this song for the singer above")
                .clicked()
            {
                add = Some(Some(i));
            }
        }
        if !q.is_empty() && self.quick.results.is_empty() {
            ui.label(RichText::new("No songs match.").small().weak());
        }
        // Nothing typed yet: what they sang before. It stays while the
        // pointer is on it, as a click takes the keyboard from the box.
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let on_list = matches!((self.quick.again, pointer), (Some(r), Some(p)) if r.contains(p));
        self.quick.again = None;
        if q.is_empty() && (in_song_box || on_list) {
            let singer = self.quick.singer.clone();
            let songs = self.sang_before(&singer, index);
            if !songs.is_empty() {
                let list = ui.vertical(|ui| {
                    ui.label(RichText::new("Sang before:").small().weak());
                    again_list(ui, &songs[..songs.len().min(8)])
                });
                self.quick.again = Some(list.response.rect);
                if let Some(a) = list.inner {
                    self.sing_again(&singer, a);
                    self.quick.again = None;
                }
            }
        }
        let Some(pick) = add else { return };
        let Some(&si) = self.quick.results.get(pick.unwrap_or(0)) else {
            return;
        };
        let song = song_ref(&index.songs[si]);
        match self.show.singer_or_add(&self.quick.singer) {
            Ok(id) => {
                self.queue(id, song);
                self.quick.song.clear();
            }
            Err(e) => self.warn(e.to_string()),
        }
    }

    fn singers_list(&mut self, ui: &mut egui::Ui, index: &Arc<LibraryIndex>) {
        let upcoming = self.show.upcoming();
        let current = self.singing_now();
        let order = self.show.rotation_order();
        if order.is_empty() {
            ui.label(
                RichText::new(
                    "No singers yet. Type a name and a song above, or right-click a song in the \
                     library (or drag it here).",
                )
                .weak(),
            );
        }
        let waits = if self.show.options.show_waits {
            self.waits(index)
        } else {
            HashMap::new()
        };
        // Where each singer is up next (1 = next).
        let place = |id: SingerId| upcoming.iter().position(|t| t.singer == id).map(|p| p + 1);
        let mut sorted: Vec<SingerId> = order.clone();
        sorted.sort_by_key(|&id| {
            (
                place(id).unwrap_or(usize::MAX),
                order.iter().position(|&x| x == id),
            )
        });
        let mut action: Option<Deferred> = None;
        // The open menu's songs: asked for by the menu a frame earlier.
        let again: Option<(SingerId, Arc<Vec<Again>>)> = self.again_menu.take().and_then(|id| {
            let name = self.show.singer(id)?.name.clone();
            Some((id, self.sang_before(&name, index)))
        });
        let photos: HashMap<SingerId, egui::TextureHandle> = sorted
            .iter()
            .filter_map(|&id| self.singer_photo(ui.ctx(), id).map(|t| (id, t)))
            .collect();
        for id in sorted {
            let Some(s) = self.show.singer(id) else {
                continue;
            };
            let n = s.queue.len();
            let in_duet = self
                .show
                .singers()
                .iter()
                .any(|o| o.queue.iter().any(|e| e.duet_with == Some(id)));
            let status = if current.contains(&id) && self.playing.is_some() {
                "🎤 singing".to_string()
            } else if s.away {
                "away".to_string()
            } else if n == 0 {
                if in_duet { "in a duet" } else { "no songs" }.to_string()
            } else {
                match place(id) {
                    Some(1) => "next".into(),
                    Some(p) => format!("#{p}"),
                    None => String::new(),
                }
            };
            let open = self.expanded == Some(id);
            let frame = egui::Frame::group(ui.style()).inner_margin(4.0);
            let (_, dropped) = ui.dnd_drop_zone::<DraggedSong, _>(frame, |ui| {
                ui.set_min_width(ui.available_width());
                let head = ui.horizontal(|ui| {
                    let arrow = if open { "⏷" } else { "⏵" };
                    if let Some(t) = photos.get(&id) {
                        ui.add(
                            egui::Image::new((t.id(), egui::vec2(22.0, 22.0))).corner_radius(11.0),
                        );
                    }
                    let phone = if self.phones.logic.guests.for_singer(s.id).is_some() {
                        " 📱"
                    } else {
                        ""
                    };
                    let party = match s.celebrate {
                        Some(Celebrate::Birthday) => " 🎂",
                        Some(Celebrate::FirstTime) if s.sung == 0 => " ⭐",
                        _ => "",
                    };
                    let mut name =
                        RichText::new(format!("{arrow} {}{phone}{party}", s.name)).strong();
                    if s.away {
                        name = name.weak();
                    }
                    let r = ui.add(
                        egui::Label::new(name)
                            .selectable(false)
                            .sense(egui::Sense::click()),
                    );
                    let wait = waits
                        .get(&id)
                        .map(|m| format!(" · ~{}", super::recap_ui::minutes(m * 60)))
                        .unwrap_or_default();
                    let info = ui.label(
                        RichText::new(format!(
                            "{status}{wait} · {n} song{}",
                            if n == 1 { "" } else { "s" }
                        ))
                        .small()
                        .weak(),
                    );
                    if !wait.is_empty() {
                        info.on_hover_text(
                            "About how long until they're up, as the phones say too. Turn it off \
                             in ⚙ Rotation.",
                        );
                    }
                    r
                });
                let r = head.inner;
                if r.clicked() {
                    self.expanded = if open { None } else { Some(id) };
                }
                r.context_menu(|ui| {
                    let pos = order.iter().position(|&x| x == id).unwrap_or(0);
                    if let Some(first) = s.queue.first().map(|e| e.id) {
                        if ui
                            .button("⏫ Sing next")
                            .on_hover_text("Moves them up to next.")
                            .clicked()
                        {
                            action = Some(Box::new(move |n: &mut Night| {
                                let _ = n.show.play_next(first);
                            }));
                            ui.close();
                        }
                    }
                    if pos > 0 && ui.button("⬆ Move up").clicked() {
                        action = Some(Box::new(move |n: &mut Night| {
                            let _ = n.show.move_singer(id, pos - 1);
                        }));
                        ui.close();
                    }
                    if ui.button("⬇ Move down").clicked() {
                        action = Some(Box::new(move |n: &mut Night| {
                            let _ = n.show.move_singer(id, pos + 1);
                        }));
                        ui.close();
                    }
                    let away = s.away;
                    let label = if away {
                        "✔ Back"
                    } else {
                        "☕ Away (skip for now)"
                    };
                    if ui.button(label).clicked() {
                        action = Some(Box::new(move |n: &mut Night| {
                            let _ = n.show.set_away(id, !away);
                        }));
                        ui.close();
                    }
                    ui.menu_button("🔁 Sing it again", |ui| {
                        let Some((_, songs)) = again.as_ref().filter(|a| a.0 == id) else {
                            ui.ctx().request_repaint();
                            self.again_menu = Some(id);
                            ui.label("…");
                            return;
                        };
                        self.again_menu = Some(id);
                        if songs.is_empty() {
                            ui.label("Nothing sung here yet.");
                            return;
                        }
                        egui::ScrollArea::vertical().min_scrolled_height(360.0).max_height(360.0).show(ui, |ui| {
                            ui.set_width(340.0);
                            if let Some(a) = again_list(ui, songs) {
                                let (a, name) = (a.clone(), s.name.clone());
                                action = Some(Box::new(move |n: &mut Night| {
                                    n.sing_again(&name, &a);
                                }));
                                ui.close();
                            }
                        });
                    })
                    .response
                    .on_hover_text("The songs they've sung here, in the key they sang them in.");
                    ui.separator();
                    let now = s.celebrate;
                    for (c, label, hover) in [
                        (
                            Some(Celebrate::Birthday),
                            "🎂 Birthday",
                            "A \"Happy birthday\" ribbon and confetti on their Up next screen, every turn tonight.",
                        ),
                        (
                            Some(Celebrate::FirstTime),
                            "⭐ First time",
                            "A \"first time up\" ribbon and confetti on their Up next screen, before their first song.",
                        ),
                        (None, "Nothing to celebrate", "No ribbon or confetti."),
                    ] {
                        if ui
                            .radio(now == c, label)
                            .on_hover_text(hover)
                            .clicked()
                        {
                            action = Some(Box::new(move |n: &mut Night| {
                                let _ = n.show.set_celebrate(id, c);
                            }));
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui.button("✏ Rename…").clicked() {
                        self.rename = Some(RenameDialog {
                            singer: id,
                            name: s.name.clone(),
                        });
                        ui.close();
                    }
                    let label = if n == 0 {
                        format!("🗑 Remove {}", s.name)
                    } else {
                        format!(
                            "🗑 Remove {} and their {n} song{}",
                            s.name,
                            if n == 1 { "" } else { "s" }
                        )
                    };
                    if ui.button(label).clicked() {
                        action = Some(Box::new(move |n: &mut Night| {
                            let _ = n.show.remove_singer(id);
                        }));
                        ui.close();
                    }
                });
                if open {
                    if s.queue.is_empty() {
                        ui.label(RichText::new("No songs queued.").small().weak());
                    }
                    for (qi, e) in s.queue.iter().enumerate() {
                        let eid = e.id;
                        let repeat =
                            self.show.options.warn_repeats && self.show.sung_tonight(&e.song);
                        ui.horizontal(|ui| {
                            let mut t = format!("{}. {} - {}", qi + 1, e.song.title, e.song.artist);
                            if let Some(d) = e.duet_with.and_then(|d| self.show.singer(d)) {
                                let away = if d.away { ", away" } else { "" };
                                t.push_str(&format!(" (with {}{away})", d.name));
                            } else if let Some(g) = self.phones.logic.guests.invited(eid) {
                                t.push_str(&format!(" (asked {})", g.name));
                            }
                            if let Some(n) = &e.note {
                                t.push_str(&format!("  📝 {n}"));
                            }
                            let mut r = ui.add(
                                egui::Label::new(RichText::new(t).small())
                                    .selectable(false)
                                    .truncate()
                                    .sense(egui::Sense::click()),
                            );
                            if let Some(n) = &e.note {
                                r = r.on_hover_text(format!("Note from {}: {n}", s.name));
                            }
                            if repeat {
                                ui.label(
                                    RichText::new("⚠")
                                        .small()
                                        .color(Color32::from_rgb(230, 160, 60)),
                                )
                                .on_hover_text("Already sung tonight");
                            }
                            r.context_menu(|ui| {
                                if ui.button("▶ Start now").clicked() {
                                    let idx = index.clone();
                                    action = Some(Box::new(move |n: &mut Night| {
                                        n.start_entry(eid, &idx)
                                    }));
                                    ui.close();
                                }
                                if ui.button("⏫ Play next").clicked() {
                                    action = Some(Box::new(move |n: &mut Night| {
                                        let _ = n.show.play_next(eid);
                                    }));
                                    ui.close();
                                }
                                if qi > 0 && ui.button("⬆ Earlier").clicked() {
                                    action = Some(Box::new(move |n: &mut Night| {
                                        let _ = n.show.move_entry(eid, qi - 1);
                                    }));
                                    ui.close();
                                }
                                if qi + 1 < s.queue.len() && ui.button("⬇ Later").clicked() {
                                    action = Some(Box::new(move |n: &mut Night| {
                                        let _ = n.show.move_entry(eid, qi + 1);
                                    }));
                                    ui.close();
                                }
                                let others: Vec<(SingerId, String)> = self
                                    .show
                                    .singers()
                                    .iter()
                                    .filter(|o| o.id != id)
                                    .map(|o| (o.id, o.name.clone()))
                                    .collect();
                                if !others.is_empty() {
                                    ui.menu_button("🎤 Sing with…", |ui| {
                                        let with = e.duet_with;
                                        if with.is_some() && ui.button("✖ Nobody (solo)").clicked()
                                        {
                                            action = Some(Box::new(move |n: &mut Night| {
                                                let _ = n.show.set_duet(eid, None);
                                            }));
                                            ui.close();
                                        }
                                        for (oid, oname) in &others {
                                            let oid = *oid;
                                            if ui
                                                .selectable_label(with == Some(oid), oname)
                                                .clicked()
                                            {
                                                action = Some(Box::new(move |n: &mut Night| {
                                                    let _ = n.show.set_duet(eid, Some(oid));
                                                }));
                                                ui.close();
                                            }
                                        }
                                    })
                                    .response
                                    .on_hover_text(
                                        "A duet: both names (and photos) show on the singer \
                                         screen and the line-up.",
                                    );
                                    ui.menu_button("👥 Give to…", |ui| {
                                        for (oid, oname) in &others {
                                            let oid = *oid;
                                            if ui.button(oname).clicked() {
                                                action = Some(Box::new(move |n: &mut Night| {
                                                    let _ = n.show.reassign_entry(eid, oid);
                                                }));
                                                ui.close();
                                            }
                                        }
                                    });
                                }
                                if ui.button("🗑 Remove").clicked() {
                                    action = Some(Box::new(move |n: &mut Night| {
                                        let _ = n.show.remove_entry(eid);
                                    }));
                                    ui.close();
                                }
                            });
                        });
                    }
                }
            });
            if let Some(d) = dropped {
                let path = d.0.clone();
                let idx = index.clone();
                action = Some(Box::new(move |n: &mut Night| {
                    n.queue_by_id(id, &path, &idx)
                }));
            }
        }
        if !self.show.history().is_empty() {
            let n = self.show.history().len();
            egui::CollapsingHeader::new(format!(
                "Tonight: {n} song{}",
                if n == 1 { "" } else { "s" }
            ))
            .id_salt("host_history")
            .show(ui, |ui| {
                for p in self.show.history().iter().rev().take(100) {
                    let t = format!("{} - {} ({})", p.singer_name, p.song.title, p.song.artist);
                    let t = if p.completed {
                        RichText::new(t)
                    } else {
                        RichText::new(format!("{t} · stopped")).weak()
                    };
                    ui.label(t.small());
                }
            });
        }
        if let Some(a) = action {
            a(self);
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context, index: &LibraryIndex) {
        let mut win = std::mem::take(&mut self.people_win);
        win.ui(ctx, self, index);
        self.people_win = win;
        let known = match &self.new_singer {
            Some(d) if d.names.open => self.known_names(),
            _ => Vec::new(),
        };
        if let Some(d) = &mut self.rename {
            let mut close = false;
            let mut save = false;
            egui::Window::new("Rename singer")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    let r = ui.add_sized([260.0, 22.0], egui::TextEdit::singleline(&mut d.name));
                    save = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.horizontal(|ui| {
                        save |= ui.button("Save").clicked();
                        close = ui.button("Cancel").clicked();
                    });
                });
            if save {
                let (id, name) = (d.singer, d.name.clone());
                match self.show.rename_singer(id, &name) {
                    Ok(()) => close = true,
                    Err(e) => self.warn(e.to_string()),
                }
            }
            if close {
                self.rename = None;
            }
        }
        if let Some(d) = &mut self.new_singer {
            let mut close = false;
            let mut save = false;
            egui::Window::new("Queue for a new singer")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.label(format!("{} - {}", d.song.title, d.song.artist));
                    let id = egui::Id::unique("host_new_singer");
                    let (r, picked) = name_box(ui, id, &mut d.name, &mut d.names, &known, 260.0);
                    if picked {
                        r.request_focus();
                    }
                    if !d.focused {
                        r.request_focus();
                        d.focused = true;
                    }
                    save = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.horizontal(|ui| {
                        save |= ui.button("Queue").clicked();
                        close = ui.button("Cancel").clicked();
                    });
                });
            if save {
                let (song, name) = (d.song.clone(), d.name.clone());
                match self.show.singer_or_add(&name) {
                    Ok(id) => {
                        self.queue(id, song);
                        close = true;
                    }
                    Err(e) => self.warn(e.to_string()),
                }
            }
            if close {
                self.new_singer = None;
            }
        }
        if self.confirm_new_night {
            let mut close = false;
            egui::Window::new("Start a new night?")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.label("This clears every singer, their queued songs and tonight's history. Rotation settings are kept, and so is the night's 📊 Recap.");
                    ui.horizontal(|ui| {
                        if ui.button("Clear and start fresh").clicked() {
                            self.new_night();
                            close = true;
                        }
                        close |= ui.button("Cancel").clicked();
                    });
                });
            if close {
                self.confirm_new_night = false;
            }
        }
    }
}

/// Seconds since 1970.
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The first code's corner now (the others take the next ones round):
/// the chosen one, or for "moving" the next corner round every minute.
fn screen_corner(c: super::settings::QrCorner, now: std::time::SystemTime) -> display::Corner {
    use super::settings::QrCorner;
    use display::Corner;
    match c {
        QrCorner::BottomRight => Corner::BottomRight,
        QrCorner::BottomLeft => Corner::BottomLeft,
        QrCorner::TopRight => Corner::TopRight,
        QrCorner::TopLeft => Corner::TopLeft,
        QrCorner::Moving => {
            let minute = now
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() / 60)
                .unwrap_or(0);
            [
                Corner::BottomRight,
                Corner::BottomLeft,
                Corner::TopLeft,
                Corner::TopRight,
            ][(minute % 4) as usize]
        }
    }
}

/// A singer's note for the KJ, as a highlighted label.
fn note_label(ui: &mut egui::Ui, note: &str) {
    ui.label(
        RichText::new(format!("📝 {note}"))
            .strong()
            .color(Color32::from_rgb(242, 193, 78)),
    )
    .on_hover_text("The singer's note, from their phone.");
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::host::bring_in;

    #[test]
    fn the_screen_follows_the_macs_green_button() {
        let now = Instant::now();
        let at = |s: f32| now + Duration::from_secs_f32(s);
        // Never touched by us: the window knows best.
        assert!(really_full(false, None, Some((true, now))));
        // Just asked for: still animating, or an old report.
        assert!(really_full(true, Some(now), Some((false, at(0.5)))));
        assert!(really_full(true, Some(at(1.0)), Some((false, now))));
        assert!(really_full(true, Some(now), None));
        // Left with the green button later.
        assert!(!really_full(true, Some(now), Some((false, at(5.0)))));
    }

    #[test]
    fn the_note_icon_is_in_the_apps_fonts() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(Default::default(), |_| {});
        let font = egui::FontId::proportional(14.0);
        let has = ctx.fonts_mut(|f| f.has_glyph(&font, '📝'));
        out.textures_delta.clear();
        assert!(has);
    }
    use crate::host::library::tests::TempDir;
    use crate::host::library::SongFiles;

    pub(crate) fn index_with(songs: &[(&str, &str, &Path)]) -> Arc<LibraryIndex> {
        Arc::new(LibraryIndex {
            songs: songs
                .iter()
                .enumerate()
                .map(|(i, (a, t, p))| Song {
                    number: i as u32 + 1,
                    artist: a.to_string(),
                    title: t.to_string(),
                    disc_id: None,
                    files: SongFiles {
                        video: Some(p.to_path_buf()),
                        ..Default::default()
                    },
                    id: p.to_path_buf(),
                    folder: PathBuf::new(),
                    folder_label: String::new(),
                    root: 0,
                    overridden: false,
                    folder_swapped: false,
                    search_key: format!("{} {}", a.to_lowercase(), t.to_lowercase()),
                    sort_artist: a.to_lowercase(),
                    sort_title: t.to_lowercase(),
                    copies: 1,
                    copy_of: None,
                })
                .collect(),
            skipped: Vec::new(),
            generation: 1,
        })
    }

    #[test]
    fn the_show_is_saved_as_it_changes_and_comes_back() {
        let d = TempDir::new("night-save");
        let idx = index_with(&[("Toto", "Africa", Path::new("/nope/a.mp4"))]);
        let ctx = egui::Context::default();
        let mut n = Night::new(
            Some(d.0.clone()),
            PlayerPrefs::default(),
            MusicPrefs::default(),
        );
        let a = n.show.add_singer("Alex").unwrap();
        n.queue_by_id(a, Path::new("/nope/a.mp4"), &idx);
        n.logic(&ctx, &idx, true);
        let back = Night::new(
            Some(d.0.clone()),
            PlayerPrefs::default(),
            MusicPrefs::default(),
        );
        assert_eq!(back.show, n.show);
    }

    /// The wheel: only between songs, never for away singers, it holds
    /// off the countdown to the next singer, and leaves the rotation as it
    /// was.
    #[test]
    fn the_wheel_waits_its_turn_and_leaves_the_rotation_alone() {
        let idx = index_with(&[("A", "B", Path::new("/nope/a.mp4"))]);
        let ctx = egui::Context::default();
        let mut n = Night::new(None, PlayerPrefs::default(), MusicPrefs::default());
        let a = n.show.add_singer("Alex").unwrap();
        let b = n.show.add_singer("Bo").unwrap();
        let c = n.show.add_singer("Cy").unwrap();
        n.show.set_away(c, true).unwrap();
        for s in [a, b] {
            n.queue_by_id(s, Path::new("/nope/a.mp4"), &idx);
        }
        assert_eq!(n.pick_candidates(), ["Alex", "Bo"]);
        n.show.options.auto_advance_secs = Some(30);
        let before = n.show.clone();

        let winner = n
            .start_pick(n.pick_candidates(), "Who?".into(), vec![])
            .expect("between songs");
        assert!(["Alex", "Bo"].contains(&winner.as_str()));
        match n.screen_view() {
            ScreenView::Pick { spin, heading, .. } => {
                assert_eq!(heading, "Who?");
                assert_eq!(spin.names[spin.winner], winner);
            }
            _ => panic!("the wheel should be on the screen"),
        }
        assert_eq!(n.pick_landed(), Some(false));
        // Someone's up and auto-advance is on, but no countdown meanwhile.
        n.logic(&ctx, &idx, true);
        assert!(n.countdown.is_none());
        assert_eq!(n.show.rotation_order(), before.rotation_order());
        assert_eq!(n.show.next(), before.next());

        n.end_pick();
        assert!(n.pick_landed().is_none());
        assert!(!matches!(n.screen_view(), ScreenView::Pick { .. }));
        n.logic(&ctx, &idx, true);
        assert!(n.countdown.is_some(), "back to normal once it's closed");

        // No spinning over a song.
        n.start_next(&idx);
        assert!(!n.can_pick());
        assert!(n
            .start_pick(vec!["Alex".into()], String::new(), vec![])
            .is_none());
        assert!(n.start_pick(vec![], String::new(), vec![]).is_none());
    }

    /// The song spin: from the whole library, but nothing sung tonight or in
    /// line, and it changes nothing by itself.
    #[test]
    fn the_wheel_picks_a_song_nobody_has_sung() {
        let mut idx = index_with(&[
            ("Toto", "Africa", Path::new("/nope/africa.mp4")),
            ("Toto", "Africa", Path::new("/nope/africa-2.mp4")),
            ("ABBA", "Waterloo", Path::new("/nope/waterloo.mp4")),
            ("Queen", "Radio Ga Ga", Path::new("/nope/radio.mp4")),
            ("Cher", "Believe", Path::new("/nope/believe.mp4")),
            ("Cher", "No File", Path::new("/nope/none.mp4")),
        ]);
        let songs = &mut Arc::get_mut(&mut idx).unwrap().songs;
        super::super::worker::mark_copies(songs);
        songs[5].files = SongFiles::default();
        let mut n = Night::new(None, PlayerPrefs::default(), MusicPrefs::default());
        let a = n.show.add_singer("Alex").unwrap();
        assert_eq!(n.songs_to_pick(&idx).len(), 4, "each once, and playable");
        // The other copy of Africa was sung, and Waterloo is in line.
        n.queue_by_id(a, Path::new("/nope/africa-2.mp4"), &idx);
        n.show.start_next();
        n.show.finish_current(true);
        n.queue_by_id(a, Path::new("/nope/waterloo.mp4"), &idx);
        let before = n.show.clone();

        let first = n.start_song_pick(&idx, "Alex", &[]).unwrap();
        assert!(["Radio Ga Ga", "Believe"].contains(&first.title.as_str()));
        match n.screen_view() {
            ScreenView::Pick {
                spin,
                heading,
                result,
                ..
            } => {
                assert_eq!(heading, "What will Alex sing?");
                assert_eq!(spin.names.len(), 2);
                let song = format!("{} - {}", first.title, first.artist);
                assert_eq!(spin.names[spin.winner], song);
                assert_eq!(result, format!("Alex sings {song}!"));
            }
            _ => panic!("the reel should be on the screen"),
        }
        // Again: the other one; and once both were passed on, either.
        let second = n
            .start_song_pick(&idx, "Alex", std::slice::from_ref(&first.id))
            .unwrap();
        assert_ne!(second.id, first.id);
        let passed = [first.id, second.id];
        assert!(n.start_song_pick(&idx, "Alex", &passed).is_some());
        assert_eq!(n.show, before, "nothing queued");
        n.end_pick();

        assert!(n
            .start_song_pick(&LibraryIndex::default(), "Alex", &[])
            .is_none());
        n.start_next(&idx);
        assert!(
            n.start_song_pick(&idx, "Alex", &[]).is_none(),
            "a song's on"
        );
    }

    /// A pad plays from the board, F1 to F8 and the remote (which shows
    /// the pads unless the host took the board off it). Tests have no
    /// sound output, so playing ends in its warning: it got that far.
    #[test]
    fn pads_play_from_the_keys_and_the_remote() {
        use crate::host::remote::Command;
        let idx = index_with(&[]);
        let mut n = Night::new(None, PlayerPrefs::default(), MusicPrefs::default());
        let tried = |n: &mut Night| {
            let m = n.message.take();
            m.is_some_and(|(t, warn)| warn && t.contains("sound output"))
        };
        n.shortcut(Shortcut::Pad(0), &idx);
        assert!(tried(&mut n), "F1: the first pad");
        n.shortcut(Shortcut::Pad(7), &idx);
        assert!(!tried(&mut n), "F8: no eighth pad on the board yet");
        let ids: Vec<u32> = n.remote_state().pads.iter().map(|p| p.id).collect();
        assert_eq!(ids.len(), crate::host::soundboard::Builtin::ALL.len());
        n.remote_command(Command::Pad { id: ids[2] }, &idx);
        assert!(tried(&mut n));
        n.remote_command(Command::Pad { id: 999 }, &idx);
        assert!(!tried(&mut n), "no such pad");
        // Taken off the remote: none shown, and none played from it.
        n.board.on_remote = false;
        assert!(n.remote_state().pads.is_empty());
        n.remote_command(Command::Pad { id: ids[2] }, &idx);
        assert!(!tried(&mut n));
        // The remote's commands as the page sends them.
        let c: Command = serde_json::from_str(r#"{"do":"pad","id":3}"#).unwrap();
        assert_eq!(c, Command::Pad { id: 3 });
        let c: Command = serde_json::from_str(r#"{"do":"pads-stop"}"#).unwrap();
        assert_eq!(c, Command::PadsStop);
    }

    #[test]
    fn the_remote_moves_singers_and_sets_the_volume_within_limits() {
        use crate::host::remote::Command;
        let idx = index_with(&[
            ("Toto", "Africa", Path::new("/nope/africa.mp4")),
            ("ABBA", "Waterloo", Path::new("/nope/waterloo.mp4")),
        ]);
        let mut n = Night::new(None, PlayerPrefs::default(), MusicPrefs::default());
        let ann = n.show.add_singer("Ann").unwrap();
        let bo = n.show.add_singer("Bo").unwrap();
        n.queue_by_id(ann, Path::new("/nope/africa.mp4"), &idx);
        n.queue_by_id(bo, Path::new("/nope/waterloo.mp4"), &idx);
        let names = |n: &Night| {
            n.remote_state()
                .up
                .iter()
                .map(|u| (u.name.clone(), u.title.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(&n),
            [
                ("Ann".into(), "Africa".into()),
                ("Bo".into(), "Waterloo".into())
            ]
        );
        let st = n.remote_state();
        assert!(st.now.is_none() && st.can_start);
        n.remote_command(Command::Music { on: false }, &idx);
        assert!(!n.remote_state().music && !n.music_prefs.enabled);
        n.remote_command(
            Command::Move {
                singer: bo,
                up: true,
            },
            &idx,
        );
        assert_eq!(names(&n)[0].0, "Bo");
        // Off either end: nothing happens.
        n.remote_command(
            Command::Move {
                singer: bo,
                up: true,
            },
            &idx,
        );
        n.remote_command(
            Command::Move {
                singer: ann,
                up: false,
            },
            &idx,
        );
        n.remote_command(
            Command::Move {
                singer: 999,
                up: false,
            },
            &idx,
        );
        assert_eq!(names(&n)[0].0, "Bo");
        n.remote_command(Command::Volume { v: 60 }, &idx);
        assert_eq!((n.remote_state().volume, n.prefs.volume), (60, 0.6));
        n.remote_command(Command::Volume { v: 9999 }, &idx);
        assert_eq!(n.remote_state().volume, 150);
        n.remote_command(Command::Music { on: true }, &idx);
        assert!(n.remote_state().music && n.music_prefs.enabled);
        // Nothing on: pausing, stopping and this song's volume do nothing.
        for c in [Command::Pause, Command::Stop, Command::SongDb { db: 5 }] {
            n.remote_command(c, &idx);
        }
        assert!(n.show.current().is_none());
        n.remote_command(Command::Next, &idx);
        let now = n.remote_state().now.unwrap();
        assert_eq!((now.name.as_str(), now.title.as_str()), ("Bo", "Waterloo"));
    }

    #[test]
    fn n_starts_the_next_singer_but_asks_during_a_song() {
        let idx = index_with(&[("A", "B", Path::new("/nope/a.mp4"))]);
        let mut n = Night::new(None, PlayerPrefs::default(), MusicPrefs::default());
        let press = |n: &mut Night, k| n.shortcut(k, &idx);
        let singing = |n: &Night| n.show.current().map(|c| c.singer);
        press(&mut n, Shortcut::NextSinger);
        assert!(singing(&n).is_none() && n.message.is_none());
        let a = n.show.add_singer("Alex").unwrap();
        let b = n.show.add_singer("Bo").unwrap();
        for s in [a, b] {
            n.queue_by_id(s, Path::new("/nope/a.mp4"), &idx);
        }
        press(&mut n, Shortcut::NextSinger);
        assert_eq!(singing(&n), Some(a));
        press(&mut n, Shortcut::NextSinger);
        assert_eq!(singing(&n), Some(a), "asks first");
        // Too long ago: asks again.
        n.skip_asked = n.skip_asked.map(|(e, at)| (e, at - SKIP_WAIT));
        press(&mut n, Shortcut::NextSinger);
        assert_eq!(singing(&n), Some(a));
        press(&mut n, Shortcut::NextSinger);
        assert_eq!(singing(&n), Some(b));
        assert!(!n.skip_pending(), "the new song isn't skipped by one press");
        // The key, within its limits, remembered for the singer.
        for _ in 0..9 {
            press(&mut n, Shortcut::KeyDown);
        }
        press(&mut n, Shortcut::KeyUp);
        let max = crate::host::keyshift::MAX_KEY;
        assert_eq!(n.player.adjust().key, 1 - max);
        let kept = n.show.adjust_for(b, Path::new("/nope/a.mp4"));
        assert_eq!(kept.key, 1 - max);
    }

    #[test]
    fn a_song_that_wont_play_goes_back_in_the_queue() {
        let d = TempDir::new("night-fail");
        let bad = d.file("A - B.mp4", b"not a video");
        let idx = index_with(&[("A", "B", &bad)]);
        let ctx = egui::Context::default();
        let mut n = Night::new(
            Some(d.0.clone()),
            PlayerPrefs::default(),
            MusicPrefs::default(),
        );
        let a = n.show.add_singer("Alex").unwrap();
        n.queue_by_id(a, &bad, &idx);
        n.start_next(&idx);
        assert!(n.show.current().is_some());
        let until = Instant::now() + Duration::from_secs(10);
        while n.show.current().is_some() && Instant::now() < until {
            n.logic(&ctx, &idx, true);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(n.show.current().is_none());
        assert_eq!(
            n.show.singer(a).unwrap().queue.len(),
            1,
            "back in the queue"
        );
        assert_eq!(n.show.singer(a).unwrap().sung, 0);
        assert!(n
            .message
            .as_ref()
            .is_some_and(|(m, warn)| *warn && m.contains("Alex")));
    }

    #[test]
    fn pixel_art_is_blown_up_in_even_blocks() {
        // 2x1: red, blue.
        let px = [255, 0, 0, 255, 0, 0, 255, 255];
        let (size, out) = super::super::screen_window::upscale_pixels([2, 1], &px, 3);
        assert_eq!(size, [6, 3]);
        for y in 0..3 {
            for x in 0..6 {
                let p = &out[(y * 6 + x) * 4..][..4];
                let want: &[u8] = if x < 3 { &px[..4] } else { &px[4..] };
                assert_eq!(p, want, "({x},{y})");
            }
        }
    }

    /// Auto-advance (on for a new night) starts someone who's up while
    /// nothing plays, but never on opening the app, after a song that
    /// wouldn't play, or with the switch off.
    #[test]
    fn auto_advance_starts_an_idle_night_unless_held() {
        let d = TempDir::new("night-auto");
        let bad = d.file("A - B.mp4", b"not a video");
        let idx = index_with(&[("A", "B", &bad)]);
        let ctx = egui::Context::default();
        let mut n = Night::new(
            Some(d.0.clone()),
            PlayerPrefs::default(),
            MusicPrefs::default(),
        );
        assert_eq!(
            n.show.options.auto_advance_secs,
            Some(crate::host::rotation::DEFAULT_AUTO_ADVANCE_SECS)
        );
        n.logic(&ctx, &idx, true);
        assert!(n.countdown.is_none(), "nobody's up");
        // Someone queues while nothing plays: the countdown starts.
        let a = n.show.add_singer("Alex").unwrap();
        n.queue_by_id(a, &bad, &idx);
        n.logic(&ctx, &idx, true);
        let at = n.countdown.expect("counting down");
        assert!(at > Instant::now() + Duration::from_secs(25));
        // When it's up, the song starts by itself.
        n.countdown = Some(Instant::now());
        n.logic(&ctx, &idx, true);
        assert!(n.show.current().is_some(), "started");
        // It won't play: back in the queue, and held there (no retrying
        // every 30 seconds).
        let until = Instant::now() + Duration::from_secs(10);
        while n.show.current().is_some() && Instant::now() < until {
            n.logic(&ctx, &idx, true);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(n.show.current().is_none());
        for _ in 0..3 {
            n.logic(&ctx, &idx, true);
        }
        assert!(n.countdown.is_none(), "held after a failure");
        // Opening the app with someone up doesn't start the night either.
        let mut back = Night::new(
            Some(d.0.clone()),
            PlayerPrefs::default(),
            MusicPrefs::default(),
        );
        back.logic(&ctx, &idx, true);
        back.logic(&ctx, &idx, true);
        assert!(back.show.next().is_some() && back.countdown.is_none());
        // With the switch off, someone new being up starts nothing.
        let mut off = Night::new(None, PlayerPrefs::default(), MusicPrefs::default());
        off.show.options.auto_advance_secs = None;
        off.logic(&ctx, &idx, true);
        let b = off.show.add_singer("Bo").unwrap();
        off.queue_by_id(b, &bad, &idx);
        off.logic(&ctx, &idx, true);
        assert!(off.countdown.is_none());
        assert_eq!(off.show.options.auto_advance_delay, 30, "delay kept");
    }

    /// When a song ends and someone's up, auto-advance shows who's up for
    /// a few seconds and then starts them, or straight away with 0; with
    /// Auto off, it waits for the host.
    /// A birthday shows on every turn, a first time only before their
    /// first song; nobody else gets a ribbon.
    #[test]
    fn birthdays_every_turn_first_times_once() {
        let d = TempDir::new("night-celebrate");
        let a_file = d.file("A - One.mp4", b"x");
        let b_file = d.file("B - Two.mp4", b"x");
        let idx = index_with(&[("A", "One", &a_file), ("B", "Two", &b_file)]);
        let mut n = Night::new(None, PlayerPrefs::default(), MusicPrefs::default());
        n.show.options.auto_advance_secs = None;
        let a = n.show.add_singer("Ann").unwrap();
        let b = n.show.add_singer("Bo").unwrap();
        let c = n.show.add_singer("Cy").unwrap();
        for _ in 0..2 {
            n.queue_by_id(a, &a_file, &idx);
            n.queue_by_id(b, &b_file, &idx);
            n.queue_by_id(c, &a_file, &idx);
        }
        n.show.set_celebrate(a, Some(Celebrate::Birthday)).unwrap();
        n.show.set_celebrate(b, Some(Celebrate::FirstTime)).unwrap();
        let cheers = |n: &Night| match n.screen_view() {
            ScreenView::UpNext { singer, cheers, .. } => (singer, cheers),
            _ => panic!("not the up next screen"),
        };
        let mut seen = Vec::new();
        for _ in 0..6 {
            seen.push(cheers(&n));
            n.start_next(&idx);
            n.song_ended(&idx);
        }
        let bday = vec![(Celebrate::Birthday, "Ann".to_string())];
        let first = vec![(Celebrate::FirstTime, "Bo".to_string())];
        assert_eq!(
            seen,
            vec![
                ("Ann".to_string(), bday.clone()),
                ("Bo".to_string(), first),
                ("Cy".to_string(), vec![]),
                ("Ann".to_string(), bday),
                ("Bo".to_string(), vec![]),
                ("Cy".to_string(), vec![]),
            ]
        );
        // Cleared: nothing.
        n.show.set_celebrate(a, None).unwrap();
        assert!(n.show.singer(a).unwrap().celebrate.is_none());
    }

    /// The audience screen says who's singing and what, who's next, and
    /// about how long until each is up; the songs in line only if asked.
    #[test]
    fn the_audience_screen_says_who_what_and_when() {
        let d = TempDir::new("night-audience");
        let file = d.file("A - One.mp4", b"x");
        let idx = index_with(&[("A", "One", &file)]);
        let mut n = Night::new(None, PlayerPrefs::default(), MusicPrefs::default());
        for name in ["Ann", "Bo", "Cy"] {
            let s = n.show.add_singer(name).unwrap();
            n.queue_by_id(s, &file, &idx);
        }
        n.start_next(&idx);
        let v = n.audience_view(&idx);
        let now = v.now.unwrap();
        assert_eq!(
            (now.names.as_str(), now.song.as_deref()),
            ("Ann", Some("One - A"))
        );
        let names: Vec<&str> = v.next.iter().map(|s| s.names.as_str()).collect();
        assert_eq!(names, ["Bo", "Cy"]);
        assert!(
            v.next.iter().all(|s| s.song.is_none()),
            "songs in line: off to begin with"
        );
        let waits: Vec<_> = v.next.iter().map(|s| s.wait.clone().unwrap()).collect();
        assert_ne!(waits[0], waits[1], "Cy waits longer than Bo: {waits:?}");
        n.look.audience.songs = true;
        n.look.audience.waits = false;
        n.look.audience.now_song = false;
        let v = n.audience_view(&idx);
        assert!(v.now.unwrap().song.is_none());
        assert!(v.next.iter().all(|s| s.song.is_some() && s.wait.is_none()));
    }

    /// The line of who's coming up names the singers after the one on
    /// now, in order, and follows the rotation as it changes.
    #[test]
    fn the_ticker_follows_the_rotation() {
        let d = TempDir::new("night-ticker");
        let file = d.file("A - One.mp4", b"x");
        let idx = index_with(&[("A", "One", &file)]);
        let ctx = egui::Context::default();
        let mut n = Night::new(None, PlayerPrefs::default(), MusicPrefs::default());
        n.show.options.auto_advance_secs = None;
        let ticker = |n: &mut Night| {
            n.update_screen(&ctx);
            n.screen.state().ticker.clone()
        };
        let ann = n.show.add_singer("Ann").unwrap();
        n.queue_by_id(ann, &file, &idx);
        n.start_next(&idx);
        assert_eq!(ticker(&mut n), None, "off to begin with");
        n.look.song_ticker = true;
        assert!(ticker(&mut n).unwrap().contains("could be next"));
        for name in ["Bo", "Cy", "Dee"] {
            let s = n.show.add_singer(name).unwrap();
            n.queue_by_id(s, &file, &idx);
        }
        assert_eq!(ticker(&mut n).unwrap(), "Up next: Bo   •   Then: Cy, Dee");
        n.song_ended(&idx);
        n.start_next(&idx);
        assert_eq!(
            n.show.current().map(|c| c.singer),
            n.show.singer_named("Bo")
        );
        let t = ticker(&mut n).unwrap();
        assert!(t.starts_with("Up next: Cy   •   Then: Dee"), "{t}");
    }

    /// Each singer's song recorded into tonight's folder, named for who
    /// and what; a take ends when the song does; and a folder that can't
    /// be made is told once, not every frame.
    #[test]
    fn each_song_is_recorded_on_its_own_when_recording_is_on() {
        let d = TempDir::new("night-rec");
        let a_file = d.file("Toto - Africa.mp4", b"x");
        let b_file = d.file("ABBA - Waterloo.mp4", b"x");
        let idx = index_with(&[("Toto", "Africa", &a_file), ("ABBA", "Waterloo", &b_file)]);
        let mut n = Night::new(None, PlayerPrefs::default(), MusicPrefs::default());
        n.show.options.auto_advance_secs = None;
        let a = n.show.add_singer("Ann").unwrap();
        let b = n.show.add_singer("Bo").unwrap();
        n.queue_by_id(a, &a_file, &idx);
        n.queue_by_id(b, &b_file, &idx);
        // Off: nothing opened, nothing recorded.
        n.record_tick();
        assert!(!n.recorder.is_open());
        // On, with tests' pretend input.
        let rec = d.0.join("recs");
        n.prefs.record.on = true;
        n.prefs.record.folder = Some(rec.clone());
        n.recorder.open_fake(1, 8_000);
        n.start_next(&idx);
        let ann = n.show.current().unwrap().started;
        n.record_follow(Some(ann), false);
        assert_eq!(n.recorder.take_key(), Some(ann));
        let path = n.recorder.take_path().unwrap().to_path_buf();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            name.ends_with(" Ann - Africa (Toto).mp3")
                || name.ends_with(" Ann - Africa (Toto).wav"),
            "{name}"
        );
        assert_eq!(
            path.parent().unwrap().parent(),
            Some(rec.as_path()),
            "tonight's folder"
        );
        n.record_follow(Some(ann), true);
        n.record_follow(Some(ann), false);
        assert_eq!(
            n.recorder.take_key(),
            Some(ann),
            "the same take through a pause"
        );
        // The song ends: so does the take.
        n.record_follow(None, false);
        assert_eq!(n.recorder.take_key(), None);
        // Bo's song, into a folder that can't be made (a file's in the way).
        std::fs::write(d.0.join("blocked"), "").unwrap();
        n.prefs.record.folder = Some(d.0.join("blocked"));
        n.start_next(&idx);
        let bo = n.show.current().unwrap().started;
        n.message = None;
        n.record_follow(Some(bo), false);
        assert!(n
            .message
            .take()
            .is_some_and(|(t, warn)| warn && t.starts_with("Not recording this song")));
        n.record_follow(Some(bo), false);
        assert!(n.message.is_none(), "told once");
        assert_eq!(n.recorder.take_key(), None);
        // Turned off: the input's closed.
        n.prefs.record.on = false;
        n.record_tick();
        assert!(!n.recorder.is_open());
    }

    /// A backup made on one computer brings the singers and past nights
    /// back on another, once: a second time adds nothing new.
    #[test]
    fn a_backup_brings_singers_and_nights_back() {
        use crate::host::people_ui::Export;
        let (old, new) = (TempDir::new("backup-old"), TempDir::new("backup-new"));
        let a_file = old.file("Toto - Africa.mp4", b"x");
        let idx = index_with(&[("Toto", "Africa", &a_file)]);
        let night = crate::host::recap::Recap {
            start: 1_766_000_000,
            end: 1_766_003_600,
            songs: Vec::new(),
        };
        crate::host::recap::keep(&old.0, &night, 1).unwrap();
        let mut n = Night::new(
            Some(old.0.clone()),
            PlayerPrefs::default(),
            MusicPrefs::default(),
        );
        let kj = bring_in::read_str("[{\"name\":\"Ann\",\"songs\":[{\"artist\":\"Toto\",\"title\":\"Africa\",\"keychange\":2}]}]");
        n.bring_in(kj).unwrap();
        let file = old.0.join("backup.json");
        n.export_singers(Export::Backup, &file).unwrap();
        let mut m = Night::new(
            Some(new.0.clone()),
            PlayerPrefs::default(),
            MusicPrefs::default(),
        );
        let inc = bring_in::read(&file).unwrap();
        let p = m.bring_in_preview(&inc, &idx);
        assert_eq!(
            p,
            crate::host::people_ui::Preview {
                known: 0,
                in_library: 1,
                new_nights: 1
            }
        );
        assert_eq!(
            m.bring_in(inc.clone()).unwrap(),
            "Brought in 1 new singer, and 1 past night."
        );
        assert_eq!(crate::host::recap::kept(&new.0).len(), 1);
        let songs = m.sang_before("Ann", &idx);
        assert_eq!(songs.len(), 1);
        assert!(songs[0].song.is_some() && songs[0].adjust.key == 2);
        // Again: nothing new.
        assert_eq!(m.bring_in_preview(&inc, &idx).new_nights, 0);
        assert_eq!(
            m.bring_in(inc).unwrap(),
            "Brought in 0 new singers, 1 singer already known got their songs added."
        );
        assert_eq!(crate::host::recap::kept(&new.0).len(), 1);
    }

    #[test]
    fn the_next_singer_starts_straight_after_a_song() {
        let d = TempDir::new("night-gap");
        let a_file = d.file("A - One.mp4", b"x");
        let b_file = d.file("B - Two.mp4", b"x");
        let idx = index_with(&[("A", "One", &a_file), ("B", "Two", &b_file)]);
        let setup = |gap: u32, auto: bool| {
            let mut n = Night::new(None, PlayerPrefs::default(), MusicPrefs::default());
            n.show.options.intro_secs = gap;
            if !auto {
                n.show.options.auto_advance_secs = None;
            }
            let a = n.show.add_singer("Ann").unwrap();
            let b = n.show.add_singer("Bo").unwrap();
            n.queue_by_id(a, &a_file, &idx);
            n.queue_by_id(b, &b_file, &idx);
            n.start_next(&idx);
            n
        };
        let mut n = setup(0, true);
        n.song_ended(&idx);
        let now = n.show.current().map(|c| c.singer);
        assert_eq!(now, n.show.singer_named("Bo"), "Bo straight on");
        assert!(n.countdown.is_none());
        // Bo's done and nobody's up: nothing starts (music can play).
        n.song_ended(&idx);
        assert!(n.show.current().is_none() && n.countdown.is_none());

        let mut n = setup(8, true);
        n.song_ended(&idx);
        assert!(n.show.current().is_none());
        let at = n.countdown.expect("the pause");
        assert!(at <= Instant::now() + Duration::from_secs(8));
        assert!(at > Instant::now() + Duration::from_secs(5));

        let mut n = setup(0, false);
        n.song_ended(&idx);
        assert!(n.show.current().is_none() && n.countdown.is_none());

        // By default: Bo's name and song on the singer screen, counting
        // down from 5, then the song.
        let mut n = setup(crate::host::rotation::DEFAULT_INTRO_SECS, true);
        n.song_ended(&idx);
        match n.screen_view() {
            ScreenView::UpNext {
                singer,
                title,
                starts_at,
                ..
            } => {
                assert_eq!((singer.as_str(), title.as_str()), ("Bo", "Two"));
                let left = starts_at.map(|at| {
                    at.saturating_duration_since(Instant::now())
                        .as_secs_f32()
                        .ceil() as u32
                });
                assert_eq!(left, Some(5));
            }
            _ => panic!("the singer screen should introduce Bo"),
        }
        let ctx = egui::Context::default();
        n.countdown = Some(Instant::now());
        n.logic(&ctx, &idx, true);
        let now = n.show.current().map(|c| c.singer);
        assert_eq!(now, n.show.singer_named("Bo"), "Bo's song after the intro");
    }

    #[test]
    fn a_new_night_keeps_the_last_ones_recap_with_its_cheers() {
        let d = TempDir::new("night-recap");
        let idx = index_with(&[("A", "B", Path::new("/nope/a.mp4"))]);
        let ctx = egui::Context::default();
        let dir = Some(d.0.clone());
        let mut n = Night::new(dir, PlayerPrefs::default(), MusicPrefs::default());
        n.show.options.auto_advance_secs = None;
        let a = n.show.add_singer("Ann").unwrap();
        for _ in 0..2 {
            n.queue_by_id(a, Path::new("/nope/a.mp4"), &idx);
        }
        n.start_next(&idx);
        let up = crate::host::keyshift::Adjust { key: 2, tempo: 100 };
        n.show.set_adjust(a, Path::new("/nope/a.mp4"), up);
        n.save_if_changed();
        n.tally.add(crate::host::reactions::Reaction::Fire);
        n.song_ended(&idx);
        // A cheer during the card still counts for that song...
        n.tally.add(crate::host::reactions::Reaction::Clap);
        n.logic(&ctx, &idx, true);
        assert_eq!(n.show.history()[0].cheers, [1, 1, 0, 0, 0]);
        assert!(n.show.history()[0].at > 0 && n.show.history()[0].ended > 0);
        // ...and none are carried to the next one.
        n.start_next(&idx);
        assert_eq!(n.show.history()[0].cheers, [1, 1, 0, 0, 0]);
        n.new_night();
        assert!(n.show.history().is_empty() && n.show.singers().is_empty());
        let kept = recap::kept(&d.0);
        assert_eq!(kept.len(), 1);
        let songs: Vec<u32> = kept[0].1.songs.iter().map(|s| s.cheer_count()).collect();
        assert_eq!(songs, [2, 0]);
        // Nothing sung: nothing to keep.
        n.new_night();
        assert_eq!(recap::kept(&d.0).len(), 1);
        // Tonight's song counts over all nights, until the recap goes.
        assert_eq!(n.sung(&idx).get(0).times, 1);
        std::fs::remove_dir_all(d.0.join("host-nights")).unwrap();
        assert_eq!(n.sung(&idx).get(0).times, 1);
        n.past_nights_changed();
        assert_eq!(n.sung(&idx).get(0).times, 0);
        // Ann is known from now on, also after a restart.
        n.save_if_changed();
        let mut n = Night::new(
            Some(d.0.clone()),
            PlayerPrefs::default(),
            MusicPrefs::default(),
        );
        let known = n.known_people();
        assert_eq!((known.len(), known[0].nights), (1, 1));
        assert_eq!(
            known[0].songs[0].id.as_deref(),
            Some(Path::new("/nope/a.mp4"))
        );
        assert_eq!(n.known_names()[0].name, "Ann");
        // Her song again, in her key, for the Ann of another night.
        n.show.add_singer("ann").unwrap();
        let songs = n.sang_before("ANN", &idx);
        assert_eq!((songs.len(), songs[0].adjust.key), (1, 2));
        n.sing_again("Ann", &songs[0]);
        assert_eq!(n.show.singers().len(), 1);
        let (ann, id) = (&n.show.singers()[0], Path::new("/nope/a.mp4"));
        assert_eq!(ann.queue[0].song.id, id);
        assert_eq!(n.show.adjust_for(ann.id, id).key, 2);
        assert!(n.message.as_ref().unwrap().0.contains("key +2"));
        // What her phone hears: she's from an earlier night. Popular here
        // only if the host wants it.
        n.phones_know(&idx);
        assert!(n.phones.logic.earlier.contains("ann"));
        assert!(n.phones.logic.popular_here.is_empty());
        n.phone_prefs.popular_here = true;
        n.phones_know(&idx);
        assert_eq!(n.phones.logic.popular_here.len(), n.sung(&idx).songs);
        // Somebody who only sings tonight isn't.
        let zed = n.show.add_singer("Zed").unwrap();
        n.queue_by_id(zed, Path::new("/nope/a.mp4"), &idx);
        for _ in 0..2 {
            n.start_next(&idx);
            n.song_ended(&idx);
        }
        assert!(n.known_people().iter().any(|p| p.name == "Zed"));
        n.phones_know(&idx);
        assert!(!n.phones.logic.earlier.contains("zed"));
        n.forget_person("Zed");
        // Forgetting her takes the regular with that name too.
        n.phones
            .logic
            .regulars
            .keep("Ann", None, false, "2026-12-21");
        n.phones
            .logic
            .regulars
            .keep("Bo", None, false, "2026-12-21");
        n.forget_person("Ann");
        assert!(n.sang_before("Ann", &idx).is_empty());
        let left: Vec<String> = n.known_people().into_iter().map(|p| p.name).collect();
        assert_eq!(left, ["Bo"]);
        n.forget_everyone();
        assert!(n.known_people().is_empty());
    }

    #[test]
    fn a_songs_volume_is_for_everyone_who_sings_it() {
        let d = TempDir::new("night-volumes");
        let id = d.file("a.mp4", b"not a real video");
        let idx = index_with(&[("A", "B", &id)]);
        let dir = Some(d.0.clone());
        let mut n = Night::new(dir.clone(), PlayerPrefs::default(), MusicPrefs::default());
        for s in ["Ann", "Bo"] {
            let s = n.show.add_singer(s).unwrap();
            n.queue_by_id(s, &id, &idx);
        }
        n.start_next(&idx);
        n.set_song_db(-4);
        n.start_next(&idx);
        assert_eq!(n.player.song_db(), -4, "Bo's turn with it");
        let back = Night::new(dir, PlayerPrefs::default(), MusicPrefs::default());
        assert_eq!(back.volumes.get(idx.songs[0].number), -4, "and after");
    }

    #[test]
    fn waits_add_up_the_songs_before() {
        let idx = index_with(&[("A", "B", Path::new("/nope/a.mp4"))]);
        let mut n = Night::new(None, PlayerPrefs::default(), MusicPrefs::default());
        let id = Path::new("/nope/a.mp4");
        let [a, b, c] = ["Ann", "Bo", "Cy"].map(|s| n.show.add_singer(s).unwrap());
        for s in [a, b, a] {
            n.queue_by_id(s, id, &idx);
        }
        n.show.options.intro_secs = 10;
        // Nothing playing and no countdown: it's up to the host.
        n.countdown = None;
        assert!(n.waits(&idx).is_empty());
        n.countdown = Some(Instant::now() + Duration::from_secs(30));
        n.played_secs.insert(id.to_path_buf(), 200);
        let w = n.waits(&idx);
        // Ann in 30 s; Bo after her song and the pause, 240 s.
        assert_eq!((w[&a], w[&b]), (1, 4));
        assert!(!w.contains_key(&c), "Cy has nothing queued");
        // In Bo's duet, Cy waits as long as Bo.
        let song = n.show.singer(b).unwrap().queue[0].id;
        n.show.set_duet(song, Some(c)).unwrap();
        assert_eq!(n.waits(&idx)[&c], 4);
        // On a break: not in line.
        n.show.set_away(b, true).unwrap();
        assert!(!n.waits(&idx).contains_key(&b));
    }

    #[test]
    fn a_duet_shows_both_names_on_the_singer_screen() {
        let idx = index_with(&[("A", "B", Path::new("/nope/a.mp4"))]);
        let mut n = Night::new(None, PlayerPrefs::default(), MusicPrefs::default());
        let a = n.show.add_singer("Ann").unwrap();
        let b = n.show.add_singer("Bo").unwrap();
        for s in [a, b] {
            n.queue_by_id(s, Path::new("/nope/a.mp4"), &idx);
        }
        let e = n.show.singer(a).unwrap().queue[0].id;
        n.show.set_duet(e, Some(b)).unwrap();
        assert_eq!(n.up_next_singers(), [a, b]);
        assert_eq!(n.idle_names(), ["Ann & Bo", "Bo"]);
        assert!(matches!(
            n.screen_view(),
            ScreenView::UpNext { singer, .. } if singer == "Ann & Bo"
        ));
        n.show.set_away(b, true).unwrap();
        assert_eq!(n.up_next_singers(), [a]);
        assert_eq!(n.idle_names(), ["Ann"]);
    }

    #[test]
    fn a_song_gone_from_the_library_goes_back_in_the_queue() {
        let idx = index_with(&[("A", "B", Path::new("/nope/b.mp4"))]);
        let mut n = Night::new(None, PlayerPrefs::default(), MusicPrefs::default());
        let a = n.show.add_singer("Alex").unwrap();
        n.queue_by_id(a, Path::new("/nope/b.mp4"), &idx);
        let empty = index_with(&[]);
        n.start_next(&empty);
        assert!(n.show.current().is_none());
        assert_eq!(n.show.singer(a).unwrap().queue.len(), 1);
    }

    /// Music playing when a singer starts: the song waits for the fade-out,
    /// then starts; with nobody up again, music comes back. Needs a sound
    /// device (skipped without one, e.g. in CI).
    #[test]
    fn music_fades_out_before_a_song_and_comes_back() {
        let d = TempDir::new("night-music");
        let music_dir = d.0.join("music");
        std::fs::create_dir_all(&music_dir).unwrap();
        let fx = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tone-440hz-1s.mp3");
        std::fs::copy(&fx, music_dir.join("Tone.mp3")).unwrap();
        let song = d.0.join("A - B.mp3");
        std::fs::copy(&fx, &song).unwrap();
        let idx = Arc::new(LibraryIndex {
            songs: vec![Song {
                files: SongFiles {
                    video: Some(song.clone()), // decoded for its audio
                    ..Default::default()
                },
                id: song.clone(),
                ..index_with(&[("A", "B", &song)]).songs[0].clone()
            }],
            ..Default::default()
        });
        let prefs = MusicPrefs {
            folders: vec![music_dir],
            wait_secs: 0,
            fade_out_secs: 0.5,
            fade_in_secs: 0.5,
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let mut n = Night::new(Some(d.0.clone()), PlayerPrefs::default(), prefs);
        let tick = |n: &mut Night| {
            n.logic(&ctx, &idx, true);
            std::thread::sleep(Duration::from_millis(10));
        };
        // Music starts by itself (when there's a sound device).
        let until = Instant::now() + Duration::from_secs(10);
        while n.player.music_title().is_none() && Instant::now() < until {
            tick(&mut n);
            if n.message
                .as_ref()
                .is_some_and(|(m, _)| m.contains("No sound output"))
            {
                eprintln!("no sound device here - skipped");
                return;
            }
        }
        assert!(n.player.music_title().is_some(), "music started");
        while n.music_gain < 0.5 {
            tick(&mut n);
        }
        // A singer is up: the song waits for the fade.
        let a = n.show.add_singer("Alex").unwrap();
        n.queue_by_id(a, &song, &idx);
        n.start_next(&idx);
        assert!(n.deferred.is_some(), "waits for the music to fade");
        assert!(n.karaoke_loading());
        let until = Instant::now() + Duration::from_secs(5);
        while n.deferred.is_some() && Instant::now() < until {
            tick(&mut n);
        }
        assert!(
            n.deferred.is_none() && !n.player.music_active(),
            "faded, then the song"
        );
        // The 1 s song ends; nobody's up, so music comes back.
        let until = Instant::now() + Duration::from_secs(15);
        while (n.playing.is_some() || n.player.music_title().is_none()) && Instant::now() < until {
            tick(&mut n);
        }
        assert!(
            n.playing.is_none() && n.player.music_title().is_some(),
            "music is back"
        );
        // Turned off: fades out and stops.
        n.music_prefs.enabled = false;
        let until = Instant::now() + Duration::from_secs(5);
        while n.player.music_active() && Instant::now() < until {
            tick(&mut n);
        }
        assert!(!n.player.music_active());
    }

    #[test]
    fn repeat_warning() {
        let idx = index_with(&[("A", "B", Path::new("/x/b.mp4"))]);
        let mut n = Night::new(None, PlayerPrefs::default(), MusicPrefs::default());
        let a = n.show.add_singer("Alex").unwrap();
        let b = n.show.add_singer("Bo").unwrap();
        n.queue_by_id(a, Path::new("/x/b.mp4"), &idx);
        n.show.start_next();
        n.show.finish_current(true);
        n.queue_by_id(b, Path::new("/x/b.mp4"), &idx);
        assert!(n
            .message
            .as_ref()
            .is_some_and(|(m, warn)| *warn && m.contains("already sung")));
    }
}
