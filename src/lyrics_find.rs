//! **🔎 Find the lyrics**: looks a song's words up on LRCLIB
//! (<https://lrclib.net>), a free lyrics database that anyone can add to,
//! often with each line's time.
//!
//! It goes online only when the user presses **Search**, and sends only
//! what they typed (the artist and title) to `lrclib.net`, over HTTPS,
//! with the app's name, version and project page as LRCLIB asks apps to
//! (its docs: "identify your client"). Nothing about the user or their
//! files. One search is one or two requests (a second, looser one when
//! the first finds nothing), and a "slow down" answer (`429`) is obeyed:
//! the button waits as long as LRCLIB says.
//!
//! LRCLIB has no terms of use or licence for the words (checked
//! 2026-12-21): like the app's own disclaimer says, the user is
//! responsible for having the right to use them.

use serde::Deserialize;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

const API: &str = "https://lrclib.net/api/search";
/// The most an answer may be (20 songs' words fit easily).
const MAX_ANSWER: u64 = 4 << 20;

/// A song LRCLIB has.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    #[serde(default)]
    pub track_name: String,
    #[serde(default)]
    pub artist_name: String,
    #[serde(default)]
    pub album_name: Option<String>,
    /// Seconds.
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub instrumental: bool,
    #[serde(default)]
    pub plain_lyrics: Option<String>,
    /// LRC: each line with its time.
    #[serde(default)]
    pub synced_lyrics: Option<String>,
}

impl Found {
    fn has_words(&self) -> bool {
        self.words().is_some()
    }

    /// The words without times.
    pub fn words(&self) -> Option<String> {
        let plain = self
            .plain_lyrics
            .as_deref()
            .map(str::trim)
            .filter(|w| !w.is_empty());
        match plain {
            Some(p) => Some(p.to_string()),
            None => self.timed().map(|t| strip_times(&t)),
        }
    }

    /// The words with each line's time (LRC), if LRCLIB has them.
    pub fn timed(&self) -> Option<String> {
        self.synced_lyrics
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
    }
}

/// LRC without its `[mm:ss.xx]` times.
fn strip_times(lrc: &str) -> String {
    lrc.lines()
        .map(|l| {
            let mut rest = l.trim();
            while let Some(r) = rest.strip_prefix('[') {
                match r.find(']') {
                    Some(end) => rest = r[end + 1..].trim_start(),
                    None => break,
                }
            }
            rest
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

/// The search: by title (and artist) when there's a title, else anything
/// matching what was typed.
pub fn params(artist: &str, title: &str) -> Vec<(&'static str, String)> {
    let (artist, title) = (artist.trim(), title.trim());
    if title.is_empty() {
        return vec![("q", artist.to_string())];
    }
    let mut p = vec![("track_name", title.to_string())];
    if !artist.is_empty() {
        p.push(("artist_name", artist.to_string()));
    }
    p
}

/// The looser second try: everything in one.
fn loose_params(artist: &str, title: &str) -> Vec<(&'static str, String)> {
    vec![(
        "q",
        format!("{} {}", artist.trim(), title.trim())
            .trim()
            .to_string(),
    )]
}

pub fn parse(answer: &str) -> Result<Vec<Found>, String> {
    serde_json::from_str(answer).map_err(|_| "LRCLIB's answer couldn't be read.".to_string())
}

/// Best first: ones with words, then (if the song's length is known) the
/// closest in length, as that's most likely the same recording; ones with
/// times before ones without.
pub fn rank(found: &mut [Found], song_secs: Option<f64>) {
    found.sort_by(|a, b| {
        let off = |f: &Found| song_secs.map(|s| (f.duration - s).abs()).unwrap_or(0.0);
        (!a.has_words())
            .cmp(&!b.has_words())
            .then(off(a).total_cmp(&off(b)))
            .then(a.timed().is_none().cmp(&b.timed().is_none()))
    });
}

/// What went wrong, for the window.
#[derive(Clone, Debug, PartialEq)]
pub enum Failed {
    /// Too many searches: try again after this long.
    Busy(Duration),
    Other(String),
}

fn user_agent() -> String {
    format!(
        "AbyssalCDG/{} (https://github.com/{})",
        env!("CARGO_PKG_VERSION"),
        crate::update::REPO
    )
}

/// One request. Blocking: run it off the UI thread.
fn get(params: &[(&'static str, String)]) -> Result<Vec<Found>, Failed> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .https_only(true)
        .http_status_as_error(false)
        .user_agent(user_agent())
        .build()
        .into();
    let mut req = agent.get(API);
    for (k, v) in params {
        req = req.query(*k, v);
    }
    let mut resp = req
        .call()
        .map_err(|e| Failed::Other(format!("Couldn't reach LRCLIB ({e}).")))?;
    let status = resp.status().as_u16();
    if status == 429 || status == 503 {
        let wait = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(30)
            .clamp(1, 600);
        return Err(Failed::Busy(Duration::from_secs(wait)));
    }
    if status != 200 {
        return Err(Failed::Other(format!("LRCLIB answered {status}.")));
    }
    let answer = resp
        .body_mut()
        .with_config()
        .limit(MAX_ANSWER)
        .read_to_string()
        .map_err(|e| Failed::Other(format!("Couldn't read LRCLIB's answer ({e}).")))?;
    parse(&answer).map_err(Failed::Other)
}

/// The search, with a looser second try if the first finds nothing.
pub fn search(artist: &str, title: &str) -> Result<Vec<Found>, Failed> {
    let first = get(&params(artist, title))?;
    if !first.is_empty() || title.trim().is_empty() || artist.trim().is_empty() {
        return Ok(first);
    }
    get(&loose_params(artist, title))
}

/// What the user picked: the words to put in the editor.
#[derive(Clone, Debug, PartialEq)]
pub struct Picked {
    pub text: String,
    /// `text` is LRC, with each line's time.
    pub timed: bool,
    /// "Toto - Africa", for the status line.
    pub what: String,
}

#[derive(Default)]
pub struct FindWindow {
    pub open: bool,
    artist: String,
    title: String,
    job: Option<Receiver<Result<Vec<Found>, Failed>>>,
    results: Option<Vec<Found>>,
    chosen: Option<usize>,
    error: Option<String>,
    wait_until: Option<Instant>,
}

impl FindWindow {
    /// Opens it, filled in with the song's artist and title.
    pub fn open_for(&mut self, artist: &str, title: &str) {
        self.open = true;
        if self.results.is_none() || (self.artist.is_empty() && self.title.is_empty()) {
            self.artist = artist.to_string();
            self.title = title.to_string();
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let (artist, title) = (self.artist.clone(), self.title.clone());
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(search(&artist, &title));
            ctx.request_repaint();
        });
        self.job = Some(rx);
        self.error = None;
        self.chosen = None;
    }

    fn poll(&mut self, song_secs: Option<f64>) {
        let Some(rx) = &self.job else { return };
        let Ok(answer) = rx.try_recv() else { return };
        self.job = None;
        match answer {
            Ok(mut found) => {
                rank(&mut found, song_secs);
                self.chosen = found.first().filter(|f| f.has_words()).map(|_| 0);
                self.results = Some(found);
            }
            Err(Failed::Busy(wait)) => {
                self.wait_until = Some(Instant::now() + wait);
                self.error = Some(format!(
                    "LRCLIB is busy: it asked for a break of {} seconds. The button waits.",
                    wait.as_secs()
                ));
            }
            Err(Failed::Other(e)) => self.error = Some(e),
        }
    }

    /// The window. `song_secs`: the loaded song's length, to find the same
    /// recording. Returns the words to use, when the user picks them.
    pub fn ui(&mut self, ctx: &egui::Context, song_secs: Option<f64>) -> Option<Picked> {
        if !self.open {
            return None;
        }
        self.poll(song_secs);
        let mut picked = None;
        let mut open = self.open;
        egui::Window::new("🔎 Find the lyrics")
            .open(&mut open)
            .default_width(520.0)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(
                        "Looks the song up on LRCLIB (lrclib.net), a free lyrics database \
                         anyone can add to. Only the artist and title you type here are sent, \
                         and only when you press Search.",
                    )
                    .weak()
                    .small(),
                );
                ui.add_space(4.0);
                let mut go = false;
                egui::Grid::new("find_lyrics_fields")
                    .num_columns(2)
                    .show(ui, |ui| {
                        ui.label("Artist");
                        let a = ui
                            .add(egui::TextEdit::singleline(&mut self.artist).desired_width(300.0));
                        ui.end_row();
                        ui.label("Title");
                        let t = ui
                            .add(egui::TextEdit::singleline(&mut self.title).desired_width(300.0));
                        ui.end_row();
                        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                        go = (a.lost_focus() || t.lost_focus()) && enter;
                    });
                let waiting = self
                    .wait_until
                    .map(|u| u.saturating_duration_since(Instant::now()))
                    .filter(|w| !w.is_zero());
                if waiting.is_none() {
                    self.wait_until = None;
                }
                let can = self.job.is_none()
                    && waiting.is_none()
                    && !(self.artist.trim().is_empty() && self.title.trim().is_empty());
                ui.horizontal(|ui| {
                    let label = match waiting {
                        Some(w) => format!("Search (in {} s)", w.as_secs() + 1),
                        None => "Search".to_string(),
                    };
                    if ui.add_enabled(can, egui::Button::new(label)).clicked() || (go && can) {
                        self.start(ctx);
                    }
                    if self.job.is_some() {
                        ui.spinner();
                        ui.label("Asking LRCLIB…");
                    }
                });
                if waiting.is_some() {
                    ctx.request_repaint_after(Duration::from_millis(500));
                }
                if let Some(e) = &self.error {
                    ui.colored_label(egui::Color32::from_rgb(230, 160, 60), format!("⚠ {e}"));
                }
                if let Some(results) = &self.results {
                    picked = results_ui(ui, results, &mut self.chosen, song_secs);
                }
            });
        self.open = open && picked.is_none();
        picked
    }
}

fn mmss(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn results_ui(
    ui: &mut egui::Ui,
    results: &[Found],
    chosen: &mut Option<usize>,
    song_secs: Option<f64>,
) -> Option<Picked> {
    ui.separator();
    if results.is_empty() {
        ui.label("LRCLIB doesn't have this song. Check the spelling, or try just the title.");
        return None;
    }
    ui.label(egui::RichText::new(format!("{} found, best first:", results.len())).weak());
    egui::ScrollArea::vertical()
        .id_salt("find_lyrics_results")
        .max_height(160.0)
        .show(ui, |ui| {
            for (i, f) in results.iter().enumerate() {
                let kind = if f.instrumental {
                    "instrumental, no words"
                } else if f.timed().is_some() {
                    "words with times"
                } else if f.has_words() {
                    "words only"
                } else {
                    "no words"
                };
                let mut text = format!("{} - {}", f.artist_name, f.track_name);
                if let Some(a) = f.album_name.as_deref().filter(|a| !a.is_empty()) {
                    text.push_str(&format!(" ({a})"));
                }
                text.push_str(&format!(" · {} · {kind}", mmss(f.duration)));
                let r = ui.add_enabled(
                    f.has_words(),
                    egui::Button::selectable(*chosen == Some(i), text).truncate(),
                );
                if r.clicked() {
                    *chosen = Some(i);
                }
            }
        });
    let f = chosen.and_then(|i| results.get(i))?;
    let words = f.words()?;
    ui.separator();
    if let Some(s) = song_secs {
        let off = f.duration - s;
        if off.abs() > 3.0 {
            ui.colored_label(
                egui::Color32::from_rgb(230, 160, 60),
                format!(
                    "⚠ This one is {} {} than your song ({} against {}): maybe another \
                     recording, so its times may not fit.",
                    mmss(off.abs()),
                    if off > 0.0 { "longer" } else { "shorter" },
                    mmss(f.duration),
                    mmss(s)
                ),
            );
        }
    }
    egui::ScrollArea::vertical()
        .id_salt("find_lyrics_preview")
        .max_height(180.0)
        .show(ui, |ui| {
            ui.label(egui::RichText::new(&words).monospace());
        });
    let what = format!("{} - {}", f.artist_name, f.track_name);
    let mut picked = None;
    ui.horizontal(|ui| {
        if let Some(timed) = f.timed() {
            if ui
                .button("Use the words and their times")
                .on_hover_text(
                    "Each line starts timed (not each word). The times are for the released \
                     recording: play it to check them against your audio.",
                )
                .clicked()
            {
                picked = Some(Picked {
                    text: timed,
                    timed: true,
                    what: what.clone(),
                });
            }
        }
        if ui
            .button("Use the words only")
            .on_hover_text("You tap along (or Auto-align) as usual.")
            .clicked()
        {
            picked = Some(Picked {
                text: words.clone(),
                timed: false,
                what: what.clone(),
            });
        }
    });
    ui.label(
        egui::RichText::new("This replaces the lyrics you have now.")
            .weak()
            .small(),
    );
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = r#"[
      {"id":1,"trackName":"Africa","artistName":"Toto","albumName":"Toto IV","duration":295.0,
       "instrumental":false,"plainLyrics":"I hear the drums\nechoing tonight",
       "syncedLyrics":"[00:12.30] I hear the drums\n[00:15.00] echoing tonight"},
      {"id":2,"trackName":"Africa","artistName":"Toto","albumName":"Live","duration":340.0,
       "instrumental":false,"plainLyrics":"I hear the drums","syncedLyrics":null},
      {"id":3,"trackName":"Africa (Instrumental)","artistName":"Toto","albumName":null,
       "duration":296.0,"instrumental":true,"plainLyrics":null,"syncedLyrics":null},
      {"id":4,"trackName":"Africa","artistName":"Toto","duration":296.0,"instrumental":false,
       "plainLyrics":null,"syncedLyrics":"[00:12.30][01:40.00] I hear the drums"}
    ]"#;

    #[test]
    fn the_answer_is_read_and_the_closest_recording_with_words_comes_first() {
        let mut found = parse(ANSWER).unwrap();
        assert_eq!(found.len(), 4);
        rank(&mut found, Some(296.5));
        // 4 (296 s, timed) and 1 (295 s, timed), then the live one, and the
        // instrumental (no words) last, though it's as long as the song.
        let order: Vec<f64> = found.iter().map(|f| f.duration).collect();
        assert_eq!(order, [296.0, 295.0, 340.0, 296.0]);
        assert!(found[3].instrumental);
        // Without the song's length: words, then times.
        let mut found = parse(ANSWER).unwrap();
        rank(&mut found, None);
        assert!(found[0].timed().is_some() && found[1].timed().is_some());
        assert!(!found[3].has_words());
    }

    #[test]
    fn words_come_without_times_even_when_only_timed_ones_exist() {
        let found = parse(ANSWER).unwrap();
        assert_eq!(
            found[0].words().unwrap(),
            "I hear the drums\nechoing tonight"
        );
        assert_eq!(found[3].words().unwrap(), "I hear the drums");
        assert_eq!(found[2].words(), None);
        assert!(parse("not json").is_err());
        assert_eq!(parse("[]").unwrap(), []);
    }

    #[test]
    fn the_search_sends_only_what_was_typed() {
        assert_eq!(
            params(" Toto ", " Africa "),
            [
                ("track_name", "Africa".to_string()),
                ("artist_name", "Toto".to_string())
            ]
        );
        assert_eq!(params("", "Africa"), [("track_name", "Africa".to_string())]);
        assert_eq!(params("Toto", ""), [("q", "Toto".to_string())]);
        assert_eq!(
            loose_params("Toto", "Africa"),
            [("q", "Toto Africa".to_string())]
        );
        let ua = user_agent();
        assert!(
            ua.starts_with("AbyssalCDG/")
                && ua.ends_with("(https://github.com/AbyssalOath/abyssal-cdg)")
        );
    }

    /// The real LRCLIB (online): `cargo test -- --ignored the_real_lrclib`.
    #[test]
    #[ignore]
    fn the_real_lrclib() {
        let found = search("Toto", "Africa").unwrap();
        assert!(found.iter().any(|f| f.has_words()), "{found:?}");
    }
}
