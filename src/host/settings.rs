//! Host mode's own settings: whether it's turned on, whether the first-launch
//! "turn on Host mode?" prompt has been shown, and the library folders.
//! Saved as `host.json` in the app's data folder - separate from the
//! editor's `preferences.json`, so host mode stays self-contained and
//! "remove Host data" can't touch editor settings.

use super::naming::NameOrder;
use super::store::STORE_FILENAME;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const SETTINGS_FILENAME: &str = "host.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedRoot {
    pub path: PathBuf,
    #[serde(default)]
    pub order: NameOrder,
    /// The user has seen the "does this look right?" preview for this
    /// folder (or picked an order themselves).
    #[serde(default)]
    pub confirmed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HostSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub prompt_shown: bool,
    #[serde(default)]
    pub roots: Vec<SavedRoot>,
    #[serde(default)]
    pub player: PlayerPrefs,
    #[serde(default)]
    pub music: MusicPrefs,
    #[serde(default)]
    pub songbook: super::songbook::SongbookPrefs,
    #[serde(default)]
    pub phones: PhonePrefs,
    /// The singer screen while nobody's up. Added in 0.4.9.
    #[serde(default)]
    pub screen: super::look::ScreenPrefs,
    /// The sound board (the same at every venue). Added in 0.5.7.
    #[serde(default)]
    pub soundboard: super::soundboard::BoardPrefs,
    /// The places the host runs nights at, each with its own copy of the
    /// four above (see [`Venue`]); `venue` is the one in use, whose
    /// settings are `player`, `music`, `screen` and `phones`. Added in
    /// 0.5.7: until then there was one set, which becomes the first venue.
    #[serde(default)]
    pub venues: Vec<Venue>,
    #[serde(default)]
    pub venue: usize,
    /// `host.json` couldn't all be read when it was loaded: where a copy
    /// of it was kept (not saved).
    #[serde(skip)]
    pub unreadable: Option<Unreadable>,
}

/// A settings file that couldn't all be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreadable {
    /// The copy kept of it.
    pub copy: Option<PathBuf>,
    /// The parts that couldn't be read (their names in the file); empty:
    /// none of it.
    pub lost: Vec<String>,
}

/// The copies of unreadable settings files start with this.
const UNREADABLE_PREFIX: &str = "host-unreadable-";

/// A place the host runs nights at, and its own settings: the sound
/// output, volumes, screen delay and the rest of Playback, background
/// music, the singer screen and the phones (Wi-Fi code included). The
/// library, the songbook and the Cloudflare relay are the same
/// everywhere.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Venue {
    pub name: String,
    #[serde(default)]
    pub player: PlayerPrefs,
    #[serde(default)]
    pub music: MusicPrefs,
    #[serde(default)]
    pub screen: super::look::ScreenPrefs,
    #[serde(default)]
    pub phones: PhonePrefs,
}

/// The first venue's name, for settings from before there were venues.
pub const FIRST_VENUE: &str = "My venue";

/// Song requests from guests' phones.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhonePrefs {
    /// Which relay passes messages between the phones and this app.
    pub relay: RelayChoice,
    /// "My own relay": its address.
    pub own_url: String,
    /// "My Cloudflare account": the relay Abyssal set up there.
    pub cloudflare: Option<CloudflareRelay>,
    /// New guests wait for the host to let them in.
    pub approve_new: bool,
    /// Song requests are open (the host can pause them, e.g. at last call).
    pub accepting: bool,
    /// Show the room's QR code on the singer screen between songs.
    pub qr_on_screen: bool,
    /// Local-only mode: the port phones connect to.
    pub local_port: u16,
    /// Local-only mode: the address phones use (empty: automatic).
    pub local_address: String,
    /// Optional "join the Wi-Fi" QR code, shown next to the room's code.
    pub wifi_name: String,
    pub wifi_password: String,
    /// Guests can ask, from their phones, for songs that aren't in the
    /// library (listed in 📝 Requests).
    pub asks: bool,
    /// The host's own song request page, if they have one: phones open it
    /// instead of asking here, and the singer screen can show its code.
    pub ask_link: String,
    /// Show the request page's QR code on the singer screen between songs
    /// (even with no phone room open).
    pub ask_link_on_screen: bool,
    /// The caption under that code.
    pub ask_link_caption: String,
    /// The host's own tip page (a payment app's link...), if they have
    /// one: its QR code on the singer screen, and a button on phones.
    /// Added in 0.5.7.
    #[serde(default)]
    pub tip_link: String,
    #[serde(default = "tip_caption")]
    pub tip_caption: String,
    #[serde(default = "yes")]
    pub tip_on_screen: bool,
    #[serde(default = "yes")]
    pub tip_on_phones: bool,
    /// How the QR codes look on the singer screen.
    pub qr: QrLook,
    /// Guests can add a photo from their phone (shown in the rotation and
    /// on the singer screen when they're up).
    pub photos: bool,
    /// The phones' Line-up shows what everyone is singing, not only who.
    pub lineup_songs: bool,
    /// Phones show the songs popular tonight. Added in 0.4.4; off by
    /// default since 0.5.0.
    pub popular: bool,
    /// Phones show the songs sung most here, over all nights. Added in
    /// 0.5.3, like the next one.
    pub popular_here: bool,
    /// Guests can change their own name.
    pub renames: bool,
    /// The KJ's remote stays paired across nights and restarts (0.5.5).
    /// Off: scanned once a night.
    pub remember_remote: bool,
    /// Guests can ask each other to sing a song together.
    pub duets: bool,
    /// Guests can cheer from their phones: reactions float up the sides of
    /// the singer screen. Added in 0.4.8.
    pub reactions: bool,
    /// Show the crowd's cheers for a few seconds after each song. Added in
    /// 0.4.8.
    pub crowd_card: bool,
}

/// Size, brightness and place of the QR codes on the singer screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QrLook {
    /// Each code's size, in percent of the screen's height.
    pub size_pct: u8,
    /// How bright the white card is, in percent (dimmer suits a dark room;
    /// too dim and phones can't read it).
    pub brightness_pct: u8,
    pub corner: QrCorner,
    /// Keep showing them while a song plays (over its picture), so guests
    /// can join any time. Added in 0.3.9.
    pub during_songs: bool,
    /// The card's color (the code's light squares). Added in 0.4.2.
    pub color: QrColor,
}

/// Colors for the QR cards: all light, so the code's black squares still
/// stand out enough for any phone to read it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QrColor {
    #[default]
    White,
    Cream,
    Yellow,
    Mint,
    Sky,
    Lavender,
    Pink,
}

impl QrColor {
    pub const ALL: [QrColor; 7] = [
        QrColor::White,
        QrColor::Cream,
        QrColor::Yellow,
        QrColor::Mint,
        QrColor::Sky,
        QrColor::Lavender,
        QrColor::Pink,
    ];

    pub fn rgb(self) -> [u8; 3] {
        match self {
            QrColor::White => [255, 255, 255],
            QrColor::Cream => [255, 244, 222],
            QrColor::Yellow => [255, 236, 150],
            QrColor::Mint => [190, 245, 215],
            QrColor::Sky => [190, 225, 255],
            QrColor::Lavender => [222, 208, 255],
            QrColor::Pink => [255, 208, 228],
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            QrColor::White => "White",
            QrColor::Cream => "Cream",
            QrColor::Yellow => "Yellow",
            QrColor::Mint => "Mint",
            QrColor::Sky => "Sky blue",
            QrColor::Lavender => "Lavender",
            QrColor::Pink => "Pink",
        }
    }
}

pub const QR_SIZE_RANGE: std::ops::RangeInclusive<u8> = 10..=35;
pub const QR_BRIGHTNESS_RANGE: std::ops::RangeInclusive<u8> = 25..=100;

impl Default for QrLook {
    fn default() -> Self {
        QrLook {
            size_pct: 22,
            brightness_pct: 100,
            corner: QrCorner::BottomRight,
            during_songs: true,
            color: QrColor::White,
        }
    }
}

impl QrLook {
    /// Within the ranges the settings offer (a hand-edited file can't make
    /// a code too small or dark to scan).
    pub fn clamped(self) -> QrLook {
        QrLook {
            size_pct: self
                .size_pct
                .clamp(*QR_SIZE_RANGE.start(), *QR_SIZE_RANGE.end()),
            brightness_pct: self
                .brightness_pct
                .clamp(*QR_BRIGHTNESS_RANGE.start(), *QR_BRIGHTNESS_RANGE.end()),
            corner: self.corner,
            during_songs: self.during_songs,
            color: self.color,
        }
    }
}

/// Which corner of the singer screen the QR codes are in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QrCorner {
    #[default]
    BottomRight,
    BottomLeft,
    TopRight,
    TopLeft,
    /// Moves round the corners every minute, so it never covers the same
    /// spot for long.
    Moving,
}

impl Default for PhonePrefs {
    fn default() -> Self {
        PhonePrefs {
            relay: RelayChoice::default(),
            own_url: String::new(),
            cloudflare: None,
            approve_new: false,
            accepting: true,
            qr_on_screen: true,
            local_port: super::local::DEFAULT_PORT,
            local_address: String::new(),
            wifi_name: String::new(),
            wifi_password: String::new(),
            asks: true,
            ask_link: String::new(),
            ask_link_on_screen: true,
            ask_link_caption: DEFAULT_ASK_CAPTION.to_string(),
            tip_link: String::new(),
            tip_caption: tip_caption(),
            tip_on_screen: true,
            tip_on_phones: true,
            qr: QrLook::default(),
            photos: true,
            lineup_songs: true,
            popular: false,
            popular_here: false,
            renames: true,
            remember_remote: false,
            duets: true,
            reactions: true,
            crowd_card: false,
        }
    }
}

pub const DEFAULT_ASK_CAPTION: &str = "Can't find a song?";

/// The tip link's caption, unless the host writes another.
pub const DEFAULT_TIP_CAPTION: &str = "Tip the KJ";

/// The longest tip caption, in characters.
pub const MAX_TIP_CAPTION_CHARS: usize = 30;

fn tip_caption() -> String {
    DEFAULT_TIP_CAPTION.to_string()
}

fn yes() -> bool {
    true
}
/// The default caption until 0.4.1: settings that still have it get the
/// new one.
const OLD_ASK_CAPTION: &str = "Request a song";

impl PhonePrefs {
    /// The chosen relay's address, if it's set up.
    pub fn relay_url(&self) -> Option<String> {
        match self.relay {
            RelayChoice::Shared => super::phones::SHARED_RELAY.map(String::from),
            RelayChoice::OwnUrl => {
                let u = self.own_url.trim().trim_end_matches('/');
                (u.starts_with("https://") || u.starts_with("http://")).then(|| u.to_string())
            }
            RelayChoice::Cloudflare => self.cloudflare.as_ref().map(|c| c.url.clone()),
            RelayChoice::Local => None,
        }
    }

    /// The host's own song request page, if it's set, a usable web
    /// address, and asking for songs is turned on.
    pub fn ask_link(&self) -> Option<String> {
        self.asks
            .then(|| super::protocol::web_link(&self.ask_link))
            .flatten()
    }

    /// The host's tip page, if it's set and a usable web address.
    pub fn tip_link(&self) -> Option<String> {
        super::protocol::web_link(&self.tip_link)
    }

    /// The tip link's caption (the usual one if it's left empty).
    pub fn tip_caption(&self) -> String {
        let c: String = self
            .tip_caption
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(MAX_TIP_CAPTION_CHARS)
            .collect();
        if c.is_empty() {
            tip_caption()
        } else {
            c
        }
    }

    /// The "join the Wi-Fi" QR code's text, if the host set one up.
    pub fn wifi_code(&self) -> Option<String> {
        let name = self.wifi_name.trim();
        (!name.is_empty()).then(|| super::local::wifi_qr_text(name, &self.wifi_password))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelayChoice {
    /// The relay the Abyssal project runs.
    #[default]
    Shared,
    /// A relay the host runs themselves (the code is in `relay/`).
    OwnUrl,
    /// Deployed by Abyssal to the host's own Cloudflare account.
    Cloudflare,
    /// No relay: this app serves phones on the local Wi-Fi itself.
    Local,
}

/// The relay Abyssal deployed to the host's Cloudflare account. The API
/// token isn't here: it's in the system's password store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudflareRelay {
    pub account_id: String,
    pub account_name: String,
    /// The Worker's name.
    pub script: String,
    /// The address phones use (workers.dev or the custom domain).
    pub url: String,
    #[serde(default)]
    pub custom_domain: Option<String>,
    /// The app version that last deployed it (so a newer app can update it).
    #[serde(default)]
    pub deployed_by: String,
}

/// Background music between singers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MusicPrefs {
    /// Play music between singers at all.
    pub enabled: bool,
    /// Where it comes from.
    pub source: MusicSource,
    pub folders: Vec<PathBuf>,
    /// 1 = as loud as the karaoke songs, with volume leveling on (else the
    /// files' own volume). Up to [`MAX_MUSIC_VOLUME`].
    pub volume: f32,
    /// Seconds to fade out when a karaoke song is about to start.
    pub fade_out_secs: f32,
    /// Seconds to fade in.
    pub fade_in_secs: f32,
    /// Seconds of quiet after a karaoke song before music starts (so it
    /// doesn't jump in between one singer and the next).
    pub wait_secs: u32,
}

impl Default for MusicPrefs {
    fn default() -> Self {
        MusicPrefs {
            enabled: true,
            source: MusicSource::Folders,
            folders: Vec::new(),
            volume: 0.7,
            fade_out_secs: 3.0,
            fade_in_secs: 4.0,
            wait_secs: 8,
        }
    }
}

/// The most the music slider goes up to.
pub const MAX_MUSIC_VOLUME: f32 = 1.5;

/// Where background music comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MusicSource {
    /// Shuffled from the host's own music folders, played by Abyssal.
    #[default]
    Folders,
    /// Whatever the host's music app is playing (Spotify, Apple Music, a
    /// browser...), paused and played through the system's media controls.
    OtherApp,
}

/// The player's settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerPrefs {
    #[serde(default = "full_volume")]
    pub volume: f32,
    /// Sound output device by name (`None` = the system default).
    #[serde(default)]
    pub device: Option<String>,
    /// Height video is decoded at: 720 or 1080.
    #[serde(default = "hd")]
    pub video_height: u32,
    /// Where the singer screen's window was last (its top-left corner,
    /// in screen points), so it opens on the same monitor - the TV - next
    /// time. Not every system lets an app place its windows (Wayland
    /// doesn't); there it opens where the system puts it.
    #[serde(default)]
    pub screen_pos: Option<[f32; 2]>,
    /// Where the audience screen was last, like `screen_pos` (0.5.7).
    #[serde(default)]
    pub audience_pos: Option<[f32; 2]>,
    /// Milliseconds the singer screen runs behind the audio, for speakers
    /// that play late (Bluetooth), by sound output: the name in `device`,
    /// or "" for the system default. None for an output: no delay.
    #[serde(default)]
    pub screen_delay_ms: BTreeMap<String, u32>,
    /// Seconds a song takes to fade out when it's stopped or skipped
    /// (0 = cut at once). Added in 0.4.9.
    #[serde(default = "stop_fade")]
    pub stop_fade_secs: f32,
    /// Play every song about equally loud (`loudness.rs`). Added in 0.4.9.
    #[serde(default = "on")]
    pub level_songs: bool,
    /// Soften quiet songs' loudest moments to get them as loud as the
    /// others (`limiter.rs`). Added in 0.5.2.
    #[serde(default = "on")]
    pub soften_peaks: bool,
    /// The same sound from both sides (`sound.rs`). Added in 0.5.7.
    #[serde(default)]
    pub mono: bool,
    /// The songs' bass, middle and treble. Added in 0.5.7.
    #[serde(default)]
    pub tone: super::sound::Tone,
    /// Background music's own sound output, by name (`None`: the songs').
    /// Added in 0.5.7.
    #[serde(default)]
    pub music_device: Option<String>,
    /// Recording each song (off unless turned on). Added in 0.5.7.
    #[serde(default)]
    pub record: super::recorder::RecordPrefs,
}

/// The longest fade offered, in seconds.
pub const MAX_STOP_FADE_SECS: f32 = 10.0;

/// The longest screen delay offered, in milliseconds.
pub const MAX_SCREEN_DELAY_MS: u32 = 500;

impl PlayerPrefs {
    /// The screen delay for the sound output chosen now.
    pub fn screen_delay(&self) -> u32 {
        let device = self.device.as_deref().unwrap_or("");
        self.screen_delay_ms
            .get(device)
            .map_or(0, |ms| (*ms).min(MAX_SCREEN_DELAY_MS))
    }

    /// The fade when a song is stopped, in range.
    pub fn stop_fade(&self) -> f32 {
        self.stop_fade_secs.clamp(0.0, MAX_STOP_FADE_SECS)
    }

    /// Sets the screen delay for the sound output chosen now.
    pub fn set_screen_delay(&mut self, ms: u32) {
        let device = self.device.clone().unwrap_or_default();
        if ms == 0 {
            self.screen_delay_ms.remove(&device);
        } else {
            self.screen_delay_ms
                .insert(device, ms.min(MAX_SCREEN_DELAY_MS));
        }
    }
}

fn full_volume() -> f32 {
    1.0
}

fn on() -> bool {
    true
}

fn stop_fade() -> f32 {
    3.0
}

fn hd() -> u32 {
    720
}

impl Default for PlayerPrefs {
    fn default() -> Self {
        PlayerPrefs {
            volume: 1.0,
            device: None,
            video_height: 720,
            screen_pos: None,
            audience_pos: None,
            stop_fade_secs: stop_fade(),
            level_songs: true,
            soften_peaks: true,
            screen_delay_ms: BTreeMap::new(),
            mono: false,
            tone: super::sound::Tone::default(),
            music_device: None,
            record: Default::default(),
        }
    }
}

/// What can still be read of a settings file that doesn't all read: each
/// part that does (a hand edit or a newer version's value spoils only its
/// own part), and the names of those that don't. Not JSON at all: none.
fn salvage(text: &str) -> (HostSettings, Vec<String>) {
    let Ok(serde_json::Value::Object(all)) = serde_json::from_str(text) else {
        return (HostSettings::default(), Vec::new());
    };
    let mut good = serde_json::Map::new();
    let mut lost = Vec::new();
    for (key, value) in all {
        let alone = serde_json::json!({ key.clone(): value.clone() });
        if serde_json::from_value::<HostSettings>(alone).is_ok() {
            good.insert(key, value);
        } else {
            lost.push(key);
        }
    }
    let s = serde_json::from_value(serde_json::Value::Object(good)).unwrap_or_default();
    (s, lost)
}

/// What a part of the settings file is called in the app.
pub fn part_name(key: &str) -> &str {
    match key {
        "enabled" | "prompt_shown" => "whether Host mode is on",
        "roots" => "your karaoke folders",
        "player" => "Playback",
        "music" => "Background music",
        "songbook" => "the songbook",
        "phones" => "Phones",
        "screen" => "Singer screen and Audience screen",
        "venues" | "venue" => "venues",
        "soundboard" => "the sound board",
        other => other,
    }
}

/// Keeps a copy of an unreadable settings file, before it's saved over.
fn keep_copy(dir: &Path, text: &str) -> Option<PathBuf> {
    let stamp = chrono::Local::now().format("%Y-%m-%d-%H%M%S");
    let path = dir.join(format!("{UNREADABLE_PREFIX}{stamp}.json"));
    std::fs::write(&path, text).ok().map(|_| path)
}

/// Where host mode keeps its files (`None` if the OS has no data folder).
pub fn data_dir(app_id: &str) -> Option<PathBuf> {
    eframe::storage_dir(app_id)
}

impl HostSettings {
    pub fn load_from(dir: Option<&Path>) -> HostSettings {
        let text = dir.and_then(|d| std::fs::read_to_string(d.join(SETTINGS_FILENAME)).ok());
        let mut s = match (&text, dir) {
            (Some(t), Some(dir)) => match serde_json::from_str::<HostSettings>(t) {
                Ok(s) => s,
                Err(_) => {
                    let (mut s, lost) = salvage(t);
                    s.unreadable = Some(Unreadable {
                        copy: keep_copy(dir, t),
                        lost,
                    });
                    // It was there, so they were asked about Host mode.
                    s.prompt_shown = true;
                    s
                }
            },
            _ => HostSettings::default(),
        };
        if s.phones.ask_link_caption.trim() == OLD_ASK_CAPTION {
            s.phones.ask_link_caption = DEFAULT_ASK_CAPTION.to_string();
        }
        s.soundboard = s.soundboard.clamped();
        s.with_a_venue()
    }

    /// At least one venue, with the settings in use (the first venue, for
    /// settings from before 0.5.7).
    fn with_a_venue(mut self) -> HostSettings {
        let s = &mut self;
        if s.venues.is_empty() {
            s.venues.push(Venue {
                name: FIRST_VENUE.into(),
                ..Default::default()
            });
            s.venue = 0;
        }
        s.venue = s.venue.min(s.venues.len() - 1);
        s.keep_venue();
        self
    }

    /// The venue in use.
    pub fn venue_name(&self) -> &str {
        self.venues.get(self.venue).map_or("", |v| v.name.as_str())
    }

    /// Copies the settings in use into their venue (and the Cloudflare
    /// relay, which is the host's own, into every venue).
    pub fn keep_venue(&mut self) {
        let relay = self.phones.cloudflare.clone();
        for v in &mut self.venues {
            v.phones.cloudflare = relay.clone();
        }
        if let Some(v) = self.venues.get_mut(self.venue) {
            v.player = self.player.clone();
            v.music = self.music.clone();
            v.screen = self.screen.clone();
            v.phones = self.phones.clone();
        }
    }

    /// Uses venue `i`'s settings from now on.
    pub fn switch_venue(&mut self, i: usize) {
        if i >= self.venues.len() {
            return;
        }
        self.keep_venue();
        self.venue = i;
        self.use_venue();
    }

    /// The venue in use's settings become the ones in use.
    fn use_venue(&mut self) {
        let v = self.venues[self.venue].clone();
        self.player = v.player;
        self.music = v.music;
        self.screen = v.screen;
        self.phones = v.phones;
    }

    /// A new venue called `name`, starting from the settings in use, and
    /// switched to. Returns its number.
    pub fn add_venue(&mut self, name: &str) -> usize {
        self.keep_venue();
        self.venues.push(Venue {
            name: name.trim().to_string(),
            ..Default::default()
        });
        self.venue = self.venues.len() - 1;
        self.keep_venue();
        self.venue
    }

    pub fn rename_venue(&mut self, i: usize, name: &str) {
        if let Some(v) = self.venues.get_mut(i) {
            v.name = name.trim().to_string();
        }
    }

    /// Removes venue `i` (not the last one left). The one in use going
    /// switches to the first.
    pub fn remove_venue(&mut self, i: usize) {
        if self.venues.len() < 2 || i >= self.venues.len() {
            return;
        }
        self.keep_venue();
        self.venues.remove(i);
        if i == self.venue {
            // (Not `switch_venue`: that would keep the removed one's
            // settings in the first.)
            self.venue = 0;
            self.use_venue();
        } else if i < self.venue {
            self.venue -= 1;
        }
    }

    /// Every singer screen picture any venue shows (`look.rs`,
    /// `collage.rs`), so the others' can be tidied away.
    pub fn pictures_in_use(&self) -> (Vec<u64>, Vec<u64>) {
        let screens = std::iter::once(&self.screen).chain(self.venues.iter().map(|v| &v.screen));
        let (mut backdrops, mut pieces) = (Vec::new(), Vec::new());
        for s in screens {
            backdrops.extend(s.picture);
            backdrops.extend(s.audience.picture);
            pieces.extend(super::collage::ids_of(&s.pictures));
        }
        (backdrops, pieces)
    }

    /// Best-effort save (temp file + rename). A failed save only means the
    /// setting isn't remembered next launch.
    pub fn save_to(&self, dir: Option<&Path>) {
        let Some(dir) = dir else { return };
        let _ = std::fs::create_dir_all(dir);
        let path = dir.join(SETTINGS_FILENAME);
        let tmp = path.with_extension("json.tmp");
        if let Ok(json) = serde_json::to_string_pretty(self) {
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }
}

/// "Turn off and remove Host data": deletes host mode's own files (song
/// numbers, name fixes, library folder list, the night, phone keys, the
/// song requests list, guests' photos, the regulars and known singers) and
/// returns the settings to keep - off, with the prompt marked as shown so it doesn't pop up again.
/// Never touches the user's song files.
pub fn remove_data(dir: Option<&Path>) -> HostSettings {
    if let Some(dir) = dir {
        let _ = std::fs::remove_file(dir.join(STORE_FILENAME));
        let _ = std::fs::remove_file(dir.join(format!("{STORE_FILENAME}.tmp")));
        super::showfile::remove(dir);
        super::cache::remove(dir);
        let _ = std::fs::remove_file(dir.join(super::phones::PHONES_FILENAME));
        let _ = std::fs::remove_file(dir.join(format!("{}.tmp", super::phones::PHONES_FILENAME)));
        let _ = std::fs::remove_file(dir.join(super::asks::ASKS_FILENAME));
        let _ = std::fs::remove_file(dir.join(format!("{}.tmp", super::asks::ASKS_FILENAME)));
        super::photos::remove_all(dir);
        super::recap::remove_all(dir);
        super::people::remove(dir);
        super::look::remove(dir);
        super::collage::remove_all(dir);
        super::loudness::remove(dir);
        super::soundboard::remove_all(dir);
        super::tips::remove(dir);
        for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            if name.starts_with(UNREADABLE_PREFIX) && name.ends_with(".json") {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
    let kept = HostSettings {
        enabled: false,
        prompt_shown: true,
        ..Default::default()
    }
    .with_a_venue();
    kept.save_to(dir);
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::library::tests::TempDir;

    /// Settings from before venues become the first venue, unchanged.
    #[test]
    fn the_tip_link_is_checked_and_its_words_kept_short() {
        let mut p = PhonePrefs::default();
        assert_eq!(
            (p.tip_link(), p.tip_caption()),
            (None, DEFAULT_TIP_CAPTION.to_string())
        );
        assert!(p.tip_on_screen && p.tip_on_phones);
        p.tip_link = " https://cash.app/$someone ".into();
        assert_eq!(p.tip_link().as_deref(), Some("https://cash.app/$someone"));
        for bad in ["javascript:alert(1)", "cash.app/x", "https://a b"] {
            p.tip_link = bad.into();
            assert_eq!(p.tip_link(), None, "{bad}");
        }
        p.tip_caption = "  Buy   me a drink  ".into();
        assert_eq!(p.tip_caption(), "Buy me a drink");
        p.tip_caption = "x".repeat(99);
        assert_eq!(p.tip_caption().chars().count(), MAX_TIP_CAPTION_CHARS);
        p.tip_caption = " ".into();
        assert_eq!(p.tip_caption(), DEFAULT_TIP_CAPTION);
        // Older settings: on, with the usual words.
        let old: PhonePrefs = serde_json::from_str("{}").unwrap_or_default();
        assert!(old.tip_on_screen && old.tip_on_phones);
        assert_eq!(old.tip_caption(), DEFAULT_TIP_CAPTION);
    }

    #[test]
    fn settings_from_before_become_the_first_venue() {
        let d = TempDir::new("settings-first-venue");
        let mut old = serde_json::json!({
            "enabled": true,
            "player": {"volume": 0.5, "device": "USB Audio"},
            "phones": {"wifi_name": "Pub"},
            "screen": {"title": "Fri karaoke"}
        });
        std::fs::write(d.0.join(SETTINGS_FILENAME), old.to_string()).unwrap();
        let s = HostSettings::load_from(Some(&d.0));
        assert_eq!(s.venues.len(), 1);
        assert_eq!(s.venue_name(), FIRST_VENUE);
        let v = &s.venues[0];
        assert_eq!(v.player.volume, 0.5);
        assert_eq!(v.player.device.as_deref(), Some("USB Audio"));
        assert_eq!(v.phones.wifi_name, "Pub");
        assert_eq!(v.screen.title, "Fri karaoke");
        assert_eq!((s.player.volume, s.phones.wifi_name.as_str()), (0.5, "Pub"));
        // A venue number past the end (a hand-edited file) is brought in.
        old["venues"] = serde_json::to_value(&s.venues).unwrap();
        old["venue"] = 7.into();
        std::fs::write(d.0.join(SETTINGS_FILENAME), old.to_string()).unwrap();
        assert_eq!(HostSettings::load_from(Some(&d.0)).venue, 0);
        // Nothing at all: one venue with the usual settings.
        let fresh = HostSettings::load_from(None);
        assert_eq!(fresh.venues.len(), 1);
        assert_eq!(fresh.venues[0].player, PlayerPrefs::default());
    }

    #[test]
    fn each_venue_keeps_its_own_settings() {
        let mut s = HostSettings::load_from(None);
        s.player.volume = 0.4;
        s.player.mono = true;
        s.music.wait_secs = 3;
        s.phones.wifi_name = "Home".into();
        s.screen.title = "Home".into();
        s.phones.cloudflare = Some(CloudflareRelay {
            account_id: "a".into(),
            account_name: "me".into(),
            script: "w".into(),
            url: "https://w.example".into(),
            custom_domain: None,
            deployed_by: String::new(),
        });
        // A new one starts as a copy, then goes its own way.
        assert_eq!(s.add_venue("  The Crown "), 1);
        assert_eq!(s.venue_name(), "The Crown");
        assert_eq!(
            (s.player.volume, s.phones.wifi_name.as_str()),
            (0.4, "Home")
        );
        s.player.volume = 0.9;
        s.player.mono = false;
        s.phones.wifi_name = "Crown".into();
        s.screen.title = "Crown".into();
        s.switch_venue(0);
        assert_eq!(s.player.volume, 0.4);
        assert!(s.player.mono);
        assert_eq!(s.music.wait_secs, 3);
        assert_eq!(
            (s.phones.wifi_name.as_str(), s.screen.title.as_str()),
            ("Home", "Home")
        );
        s.switch_venue(1);
        assert_eq!(s.player.volume, 0.9);
        assert_eq!(s.phones.wifi_name, "Crown");
        // The Cloudflare relay is the host's own, the same everywhere.
        s.phones.cloudflare.as_mut().unwrap().url = "https://new.example".into();
        s.switch_venue(0);
        assert_eq!(
            s.phones.cloudflare.as_ref().unwrap().url,
            "https://new.example"
        );
        s.switch_venue(5);
        assert_eq!(s.venue, 0, "no such venue: nothing changes");
        // Renamed; then one removed: the one in use stays in use.
        s.rename_venue(1, " Crown & Anchor ");
        assert_eq!(s.venues[1].name, "Crown & Anchor");
        s.add_venue("Third");
        s.switch_venue(2);
        s.remove_venue(0);
        assert_eq!((s.venue, s.venue_name()), (1, "Third"));
        s.remove_venue(1);
        assert_eq!(s.venue_name(), "Crown & Anchor");
        assert_eq!(s.player.volume, 0.9);
        s.remove_venue(0);
        assert_eq!(s.venues.len(), 1, "the last one stays");
    }

    #[test]
    fn every_venues_pictures_are_kept() {
        let mut s = HostSettings::load_from(None);
        s.screen.picture = Some(1);
        s.add_venue("Two");
        s.screen.picture = Some(2);
        s.screen.pictures.push(crate::host::collage::Picture {
            also: vec![30],
            ..Default::default()
        });
        s.keep_venue();
        let (backdrops, pieces) = s.pictures_in_use();
        assert!(backdrops.contains(&1) && backdrops.contains(&2));
        assert!(pieces.contains(&30));
    }

    /// A settings file that doesn't all read: a copy is kept, and every
    /// part that still reads is used.
    #[test]
    fn an_unreadable_settings_file_is_kept_and_what_reads_is_used() {
        let d = TempDir::new("settings-unreadable");
        let path = d.0.join(SETTINGS_FILENAME);
        let broken = r#"{"enabled": true, "roots": [{"path": "/k", "order": "auto"}],
            "player": {"volume": 0.4}, "screen": {"title": "Fri"}}"#;
        std::fs::write(&path, broken).unwrap();
        let s = HostSettings::load_from(Some(&d.0));
        assert!(s.enabled && s.prompt_shown);
        assert_eq!((s.player.volume, s.screen.title.as_str()), (0.4, "Fri"));
        assert!(s.roots.is_empty());
        let u = s.unreadable.clone().unwrap();
        assert_eq!(u.lost, vec!["roots".to_string()]);
        let copy = u.copy.unwrap();
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), broken);
        // Saved again: it reads, with no note.
        s.save_to(Some(&d.0));
        assert!(HostSettings::load_from(Some(&d.0)).unreadable.is_none());
        // Not JSON at all: the usual settings, and a copy.
        std::fs::write(&path, "{\"enabled\": tr").unwrap();
        let s = HostSettings::load_from(Some(&d.0));
        assert!(!s.enabled && s.prompt_shown);
        assert!(s.unreadable.unwrap().lost.is_empty());
        // Removing Host data takes the copies too.
        remove_data(Some(&d.0));
        assert!(!copy.exists());
    }

    /// The old default caption under the request page's code becomes the
    /// new one; one the host typed stays.
    #[test]
    fn the_old_default_request_caption_gets_the_new_wording() {
        let d = TempDir::new("settings-caption");
        let mut s = HostSettings::default();
        s.phones.ask_link_caption = "Request a song".into();
        s.save_to(Some(&d.0));
        let back = HostSettings::load_from(Some(&d.0));
        assert_eq!(back.phones.ask_link_caption, DEFAULT_ASK_CAPTION);
        assert_eq!(back.phones.qr.color, QrColor::White);
        s.phones.ask_link_caption = "Ask Donnie".into();
        s.save_to(Some(&d.0));
        let back = HostSettings::load_from(Some(&d.0));
        assert_eq!(back.phones.ask_link_caption, "Ask Donnie");
    }

    #[test]
    fn each_sound_output_keeps_its_own_screen_delay() {
        let d = TempDir::new("settings-delay");
        let mut s = HostSettings::default();
        assert_eq!(s.player.screen_delay(), 0);
        s.player.set_screen_delay(80);
        s.player.device = Some("PA".into());
        assert_eq!(s.player.screen_delay(), 0);
        s.player.set_screen_delay(9999);
        s.save_to(Some(&d.0));
        let mut back = HostSettings::load_from(Some(&d.0)).player;
        assert_eq!(back.screen_delay(), MAX_SCREEN_DELAY_MS);
        back.device = None;
        assert_eq!(back.screen_delay(), 80);
        back.set_screen_delay(0);
        assert_eq!(back.screen_delay_ms.len(), 1, "no delay isn't kept");
        // Settings from before there was a delay.
        let old: PlayerPrefs = serde_json::from_str(r#"{"volume":0.5}"#).unwrap();
        assert_eq!(old.screen_delay(), 0);
    }

    #[test]
    fn mono_tone_and_the_music_output_are_kept_and_start_off() {
        // Settings from before 0.5.7.
        let old: PlayerPrefs = serde_json::from_str(r#"{"volume":0.5}"#).unwrap();
        assert!(!old.mono && !old.tone.on && old.music_device.is_none());
        let d = TempDir::new("settings");
        let mut s = HostSettings::default();
        s.player.mono = true;
        s.player.tone = super::super::sound::Tone {
            on: true,
            bass: -4,
            middle: 0,
            treble: 3,
        };
        s.player.music_device = Some("USB Audio 3/4".into());
        s.save_to(Some(&d.0));
        assert_eq!(HostSettings::load_from(Some(&d.0)).player, s.player);
    }

    #[test]
    fn round_trip_and_defaults() {
        let d = TempDir::new("settings");
        // Nothing saved: the usual settings, as the first venue.
        let usual = HostSettings::default().with_a_venue();
        assert_eq!(HostSettings::load_from(Some(&d.0)), usual);
        let s = HostSettings {
            enabled: true,
            prompt_shown: true,
            roots: vec![SavedRoot {
                path: "/music/karaoke".into(),
                order: NameOrder::Auto,
                confirmed: true,
            }],
            ..Default::default()
        }
        .with_a_venue();
        s.save_to(Some(&d.0));
        assert_eq!(HostSettings::load_from(Some(&d.0)), s);
        std::fs::write(d.0.join(SETTINGS_FILENAME), "garbage").unwrap();
        // (A copy of it kept, and the note about that: see
        // `an_unreadable_settings_file_is_kept_and_what_reads_is_used`.)
        let mut back = HostSettings::load_from(Some(&d.0));
        assert!(back.unreadable.take().is_some() && back.prompt_shown);
        back.prompt_shown = false;
        assert_eq!(back, usual);
        assert_eq!(HostSettings::load_from(None), usual);
    }

    #[test]
    fn remove_data_deletes_host_files_only() {
        let d = TempDir::new("remove");
        let song = d.file("songs/A - B.mp4", b"keep me");
        let other = d.file("preferences.json", b"{}");
        std::fs::write(d.0.join(STORE_FILENAME), "{}").unwrap();
        let cache = d.0.join(crate::host::cache::CACHE_FILENAME);
        std::fs::write(&cache, "{}").unwrap();
        let asks = d.0.join(crate::host::asks::ASKS_FILENAME);
        std::fs::write(&asks, "{}").unwrap();
        let picture = d.0.join("host-screen-picture.jpg");
        std::fs::write(&picture, "x").unwrap();
        let logo = d.file("host-screen-pictures/17.png", b"x");
        let volumes = d.0.join(crate::host::loudness::VOLUMES_FILENAME);
        std::fs::write(&volumes, "{}").unwrap();
        let people = d.0.join(crate::host::people::PEOPLE_FILENAME);
        std::fs::write(&people, "{}").unwrap();
        let night = crate::host::recap::Recap::default();
        crate::host::recap::keep(&d.0, &night, 1).unwrap();
        HostSettings {
            enabled: true,
            prompt_shown: true,
            roots: vec![SavedRoot {
                path: d.0.join("songs"),
                order: NameOrder::ArtistTitle,
                confirmed: true,
            }],
            ..Default::default()
        }
        .save_to(Some(&d.0));
        let kept = remove_data(Some(&d.0));
        assert!(!kept.enabled && kept.prompt_shown && kept.roots.is_empty());
        assert_eq!(HostSettings::load_from(Some(&d.0)), kept);
        assert!(!d.0.join(STORE_FILENAME).exists());
        assert!(!cache.exists(), "the library cache goes too");
        assert!(!asks.exists(), "and the song requests");
        assert!(!picture.exists(), "and the singer screen's picture");
        assert!(!logo.exists(), "and the pictures on top");
        assert!(!volumes.exists(), "and songs' volumes");
        assert!(!people.exists(), "and known singers");
        assert!(crate::host::recap::kept(&d.0).is_empty(), "and past nights");
        assert!(song.exists(), "song files are never touched");
        assert!(other.exists(), "editor files are never touched");
    }
}
