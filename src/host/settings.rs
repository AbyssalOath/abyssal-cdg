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
}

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
            stop_fade_secs: stop_fade(),
            level_songs: true,
            soften_peaks: true,
            screen_delay_ms: BTreeMap::new(),
        }
    }
}

/// Where host mode keeps its files (`None` if the OS has no data folder).
pub fn data_dir(app_id: &str) -> Option<PathBuf> {
    eframe::storage_dir(app_id)
}

impl HostSettings {
    pub fn load_from(dir: Option<&Path>) -> HostSettings {
        let mut s: HostSettings = dir
            .and_then(|d| std::fs::read_to_string(d.join(SETTINGS_FILENAME)).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        if s.phones.ask_link_caption.trim() == OLD_ASK_CAPTION {
            s.phones.ask_link_caption = DEFAULT_ASK_CAPTION.to_string();
        }
        s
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
    }
    let kept = HostSettings {
        enabled: false,
        prompt_shown: true,
        ..Default::default()
    };
    kept.save_to(dir);
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::library::tests::TempDir;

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
    fn round_trip_and_defaults() {
        let d = TempDir::new("settings");
        assert_eq!(HostSettings::load_from(Some(&d.0)), HostSettings::default());
        let s = HostSettings {
            enabled: true,
            prompt_shown: true,
            roots: vec![SavedRoot {
                path: "/music/karaoke".into(),
                order: NameOrder::Auto,
                confirmed: true,
            }],
            ..Default::default()
        };
        s.save_to(Some(&d.0));
        assert_eq!(HostSettings::load_from(Some(&d.0)), s);
        std::fs::write(d.0.join(SETTINGS_FILENAME), "garbage").unwrap();
        assert_eq!(HostSettings::load_from(Some(&d.0)), HostSettings::default());
        assert_eq!(HostSettings::load_from(None), HostSettings::default());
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
