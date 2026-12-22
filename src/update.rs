//! The optional "a new version is out" notice.
//!
//! Off until the user says yes: Abyssal tells people that nothing leaves
//! their computer unless they ask for it. When it's on, GitHub is asked
//! about once a day which release is the latest, and nothing is sent along
//! but the request itself. It only tells: the user downloads and installs
//! the new version themselves, in their browser.
//!
//! What GitHub answers is never trusted with an address: only the version
//! number and the names of the files are read, and the links are built here.

use eframe::egui;
use serde::{Deserialize, Serialize};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const API: &str = "https://api.github.com";
pub(crate) const REPO: &str = "AbyssalOath/abyssal-cdg";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const DAY: u64 = 24 * 60 * 60;
/// After a check that failed (no internet), how long until the next.
const RETRY: Duration = Duration::from_secs(60 * 60);
/// GitHub's answer is far smaller than this.
const MAX_ANSWER: u64 = 2 * 1024 * 1024;

/// Kept in `preferences.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdatePrefs {
    /// Look for new versions? `None`: not asked yet.
    pub on: Option<bool>,
    /// When GitHub last answered, in seconds since 1970.
    pub checked: u64,
    /// The latest release then.
    pub found: Option<Release>,
    /// "Skip this version".
    pub skipped: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Release {
    /// "0.5.4".
    pub version: String,
    /// The file for this computer, if the release has one.
    #[serde(default)]
    pub file: Option<String>,
}

/// "0.5.4" or "v0.5.4" as numbers. Anything else isn't one of our versions.
fn parse(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.strip_prefix('v').unwrap_or(version).split('.');
    let mut next = || {
        let p = parts.next()?;
        let digits = !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| p.parse().ok()).flatten()
    };
    let v = [next()?, next()?, next()?];
    parts.next().is_none().then_some(v)
}

fn is_newer(version: &str, than: &str) -> bool {
    matches!((parse(version), parse(than)), (Some(a), Some(b)) if a > b)
}

/// The kind of computer (and, on Linux, of install) to pick a file for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Windows,
    MacArm,
    MacIntel,
    AppImage,
    Deb,
}

impl Kind {
    fn here() -> Option<Kind> {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("windows", "x86_64") => Some(Kind::Windows),
            ("macos", "aarch64") => Some(Kind::MacArm),
            ("macos", "x86_64") => Some(Kind::MacIntel),
            ("linux", "x86_64") => {
                let installed = std::env::current_exe().is_ok_and(|p| p.starts_with("/usr"));
                let appimage = std::env::var_os("APPIMAGE").is_some();
                Some(if installed && !appimage {
                    Kind::Deb
                } else {
                    Kind::AppImage
                })
            }
            _ => None,
        }
    }

    /// The release's file for it, as `release.yml` names them.
    fn file(self, version: &str) -> String {
        let end = match self {
            Kind::Windows => "x64-setup.exe",
            Kind::MacArm => "aarch64.dmg",
            Kind::MacIntel => "x64.dmg",
            Kind::AppImage => "amd64.AppImage",
            Kind::Deb => "amd64.deb",
        };
        format!("Abyssal-CDG-Creator_{version}_{end}")
    }
}

fn read_answer(answer: &str, kind: Option<Kind>) -> Result<Release, String> {
    let v: serde_json::Value =
        serde_json::from_str(answer).map_err(|_| "GitHub's answer made no sense.".to_string())?;
    let [a, b, c] = v["tag_name"]
        .as_str()
        .and_then(parse)
        .ok_or("GitHub's answer has no version in it.")?;
    let version = format!("{a}.{b}.{c}");
    let file = kind.map(|k| k.file(&version)).filter(|name| {
        let files = v["assets"].as_array();
        files.is_some_and(|l| l.iter().any(|f| f["name"] == name.as_str()))
    });
    Ok(Release { version, file })
}

/// Asks GitHub for the latest release. Blocking: run it off the UI thread.
fn fetch(api: &str) -> Result<Release, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .https_only(api.starts_with("https:"))
        // GitHub wants a name. Not the version: that's nobody's business.
        .user_agent("AbyssalCDG")
        .build()
        .into();
    let mut resp = agent
        .get(format!("{api}/repos/{REPO}/releases/latest"))
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("Couldn't reach GitHub ({e})."))?;
    let answer = resp
        .body_mut()
        .with_config()
        .limit(MAX_ANSWER)
        .read_to_string()
        .map_err(|e| format!("Couldn't read GitHub's answer ({e})."))?;
    read_answer(&answer, Kind::here())
}

fn page_url(version: &str) -> String {
    format!("https://github.com/{REPO}/releases/tag/v{version}")
}

impl Release {
    fn download_url(&self) -> Option<String> {
        let version = &self.version;
        self.file
            .as_ref()
            // (Read back from a file on disk: still only our own names.)
            .filter(|f| Kind::here().is_some_and(|k| k.file(version) == **f))
            .map(|f| format!("https://github.com/{REPO}/releases/download/v{version}/{f}"))
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl UpdatePrefs {
    /// Time for the daily check? (Also if the clock was set back.)
    fn due(&self, now: u64) -> bool {
        self.on == Some(true) && (self.checked > now || now - self.checked >= DAY)
    }

    /// The release to tell about, if there's a newer one.
    fn news(&self) -> Option<&Release> {
        let newer = self.found.as_ref()?;
        (is_newer(&newer.version, CURRENT) && self.skipped.as_ref() != Some(&newer.version))
            .then_some(newer)
    }

    fn answered(&mut self, r: Release, now: u64) {
        self.found = Some(r);
        self.checked = now;
    }
}

/// The check, the line at the top of the window and the Updates window.
#[derive(Default)]
pub struct Updates {
    pub open: bool,
    job: Option<Receiver<Result<Release, String>>>,
    /// The check running was asked for: say how it went.
    asked: bool,
    error: Option<String>,
    failed: Option<Instant>,
    /// "Later": until the next start.
    later: bool,
    /// The line is up. It only comes up at a quiet moment, but then stays:
    /// one that comes and goes would move everything under it.
    up: bool,
}

impl Updates {
    fn check(&mut self, ctx: &egui::Context, asked: bool) {
        if self.job.is_some() {
            self.asked |= asked;
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(fetch(API));
            ctx.request_repaint();
        });
        self.job = Some(rx);
        self.asked = asked;
        self.error = None;
    }

    /// Starts the daily check when it's due (and `quiet`), and takes in the
    /// answer. True if `prefs` changed.
    pub fn tick(&mut self, ctx: &egui::Context, prefs: &mut UpdatePrefs, quiet: bool) -> bool {
        if let Some(job) = &self.job {
            let answer = match job.try_recv() {
                Ok(a) => a,
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => Err("The check stopped.".to_string()),
            };
            self.job = None;
            return self.take(answer, prefs);
        }
        let waiting = self.failed.is_some_and(|t| t.elapsed() < RETRY);
        if quiet && !waiting && prefs.due(unix_now()) {
            self.check(ctx, false);
        }
        false
    }

    fn take(&mut self, answer: Result<Release, String>, prefs: &mut UpdatePrefs) -> bool {
        match answer {
            Ok(r) => {
                prefs.answered(r, unix_now());
                self.failed = None;
                true
            }
            Err(e) => {
                self.failed = Some(Instant::now());
                // Nobody asked: no internet isn't worth a message.
                self.error = self.asked.then_some(e);
                false
            }
        }
    }

    /// The line at the top of the window: the question (once), or the news.
    /// It comes up only when `quiet`. True if `prefs` changed.
    pub fn bar(&mut self, ui: &mut egui::Ui, prefs: &mut UpdatePrefs, quiet: bool) -> bool {
        let ask = prefs.on.is_none();
        let news = prefs.news().filter(|_| prefs.on == Some(true)).cloned();
        if self.later || self.open || !(ask || news.is_some()) {
            self.up = false;
            return false;
        }
        self.up |= quiet;
        if !self.up {
            return false;
        }
        let mut changed = false;
        egui::Panel::top("update_bar").show(ui, |ui| {
            ui.add_space(3.0);
            ui.horizontal_wrapped(|ui| {
                if let Some(r) = &news {
                    changed = self.news_ui(ui, r, prefs);
                } else {
                    ui.label("Shall Abyssal tell you when a new version is out?")
                        .on_hover_text(PRIVACY);
                    for (label, on) in [("Yes, please", true), ("No, thanks", false)] {
                        if ui.button(label).on_hover_text(PRIVACY).clicked() {
                            prefs.on = Some(on);
                            changed = true;
                        }
                    }
                    ui.weak("It asks GitHub once a day.");
                }
            });
            ui.add_space(3.0);
        });
        changed
    }

    fn news_ui(&mut self, ui: &mut egui::Ui, r: &Release, prefs: &mut UpdatePrefs) -> bool {
        let version = &r.version;
        ui.strong(format!("⬆ Abyssal {version} is out."));
        ui.weak(format!("You have {CURRENT}."));
        if let Some(url) = r.download_url() {
            if ui
                .button("Download")
                .on_hover_text(
                    "Your browser downloads it. Close Abyssal before you install it. Your \
                     projects and settings stay.",
                )
                .clicked()
            {
                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
            }
        }
        if ui
            .button("What's new")
            .on_hover_text("Its page on GitHub, with every download.")
            .clicked()
        {
            ui.ctx().open_url(egui::OpenUrl::new_tab(page_url(version)));
        }
        if !self.open
            && ui
                .button("Later")
                .on_hover_text("Tells you again the next time you start Abyssal.")
                .clicked()
        {
            self.later = true;
        }
        let skip = ui
            .button("Skip this version")
            .on_hover_text("Tells you again when there's a newer one than this.")
            .clicked();
        if skip {
            prefs.skipped = Some(version.clone());
        }
        skip
    }

    /// The Updates window. True if `prefs` changed.
    pub fn window(&mut self, ctx: &egui::Context, prefs: &mut UpdatePrefs) -> bool {
        if !self.open {
            return false;
        }
        let (mut open, mut changed) = (true, false);
        egui::Window::new("Updates")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_max_width(440.0);
                ui.label(format!("You have Abyssal {CURRENT}."));
                let mut on = prefs.on == Some(true);
                if ui
                    .checkbox(&mut on, "Tell me when a new version is out")
                    .changed()
                {
                    prefs.on = Some(on);
                    changed = true;
                }
                ui.label(egui::RichText::new(PRIVACY).small().weak());
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let busy = self.job.is_some();
                    if ui
                        .add_enabled(!busy, egui::Button::new("Check now"))
                        .clicked()
                    {
                        self.check(ui.ctx(), true);
                        // Asked for: a skipped version counts again.
                        changed |= prefs.skipped.take().is_some();
                    }
                    if busy {
                        ui.spinner();
                    } else if let Some(e) = &self.error {
                        ui.colored_label(ui.visuals().warn_fg_color, e);
                    } else if prefs.checked > 0 && prefs.news().is_none() {
                        let skipped = prefs
                            .found
                            .as_ref()
                            .filter(|r| is_newer(&r.version, CURRENT));
                        ui.label(match skipped {
                            Some(r) => format!("You skipped {}.", r.version),
                            None => "✔ You have the newest version.".to_string(),
                        });
                        ui.weak(ago(unix_now().saturating_sub(prefs.checked)));
                    }
                });
                if let Some(r) = prefs.news().cloned() {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| changed |= self.news_ui(ui, &r, prefs));
                }
            });
        self.open = open;
        changed
    }
}

const PRIVACY: &str =
    "About once a day, Abyssal asks GitHub which version is the latest. It sends \
                       nothing about you or your songs, but like any website, GitHub sees your \
                       internet address. Nothing is downloaded or installed by itself.";

fn ago(secs: u64) -> String {
    let (n, unit) = match secs {
        0..60 => return "Checked just now.".into(),
        60..3600 => (secs / 60, "minute"),
        3600..DAY => (secs / 3600, "hour"),
        _ => (secs / DAY, "day"),
    };
    format!("Checked {n} {unit}{} ago.", if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn release(version: &str) -> Release {
        Release {
            version: version.into(),
            file: None,
        }
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(is_newer("0.5.10", "0.5.9") && is_newer("v1.0.0", "0.9.9"));
        assert!(!is_newer("0.5.4", "0.5.4") && !is_newer("0.4.9", "0.5.0"));
        for odd in ["", "v", "1.2", "1.2.3.4", "1.2.3-beta", "1.+2.3", "../../x"] {
            assert_eq!(parse(odd), None, "{odd}");
        }
        assert!(parse(CURRENT).is_some());
    }

    #[test]
    fn the_answer_gives_a_version_and_the_file_for_this_kind() {
        let answer = r#"{"tag_name":"v0.9.1","html_url":"https://evil.example/","assets":[
            {"name":"Abyssal-CDG-Creator_0.9.1_x64.dmg","browser_download_url":"https://evil.example/"},
            {"name":"Abyssal-CDG-Creator_0.9.1_x64-setup.exe"}]}"#;
        let got = read_answer(answer, Some(Kind::MacIntel)).unwrap();
        assert_eq!(got.version, "0.9.1");
        assert_eq!(
            got.file.as_deref(),
            Some("Abyssal-CDG-Creator_0.9.1_x64.dmg")
        );
        // No file for this one: just the page.
        assert_eq!(read_answer(answer, Some(Kind::Deb)).unwrap().file, None);
        assert_eq!(read_answer(answer, None).unwrap().file, None);
        for bad in ["", "[]", "{}", r#"{"tag_name":"v1/../x"}"#] {
            assert!(read_answer(bad, None).is_err(), "{bad}");
        }
        // A file name that isn't ours never becomes a link.
        let mut odd = release("0.9.1");
        odd.file = Some("../../../x".into());
        assert_eq!(odd.download_url(), None);
    }

    #[test]
    fn asks_once_a_day_and_only_with_a_yes() {
        let mut p = UpdatePrefs::default();
        assert!(!p.due(10 * DAY), "not asked yet");
        p.on = Some(false);
        assert!(!p.due(10 * DAY));
        p.on = Some(true);
        assert!(p.due(10 * DAY));
        p.answered(release("0.0.1"), 10 * DAY);
        assert!(!p.due(11 * DAY - 1) && p.due(11 * DAY));
        assert!(p.due(9 * DAY), "the clock was set back");
    }

    #[test]
    fn tells_about_newer_ones_until_skipped() {
        let mut p = UpdatePrefs {
            found: Some(release(CURRENT)),
            ..Default::default()
        };
        assert_eq!(p.news(), None);
        p.found = Some(release("999.0.0"));
        assert!(p.news().is_some());
        p.skipped = Some("999.0.0".into());
        assert_eq!(p.news(), None);
        p.found = Some(release("999.0.1"));
        assert!(p.news().is_some());
    }

    #[test]
    fn a_failed_check_is_quiet_unless_it_was_asked_for() {
        let (mut u, mut p) = (Updates::default(), UpdatePrefs::default());
        assert!(!u.take(Err("no".into()), &mut p));
        assert_eq!((u.error.as_deref(), p.checked), (None, 0));
        u.asked = true;
        u.take(Err("no".into()), &mut p);
        assert_eq!(u.error.as_deref(), Some("no"));
        assert!(u.take(Ok(release("0.0.1")), &mut p));
        assert!(p.checked > 0 && u.failed.is_none());
    }

    /// The line never comes up while a song plays, and then doesn't go
    /// away by itself.
    #[test]
    fn the_line_waits_for_a_quiet_moment() {
        let (mut u, mut p) = (Updates::default(), UpdatePrefs::default());
        let ctx = egui::Context::default();
        let mut show = |quiet: bool| {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                u.bar(ui, &mut p, quiet);
            });
            out.textures_delta.clear();
            u.up
        };
        assert_eq!([show(false), show(true), show(false)], [false, true, true]);
    }

    #[test]
    fn the_request_says_nothing_about_the_user() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", l.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut asked = Vec::new();
            let mut buf = [0; 1024];
            while !asked.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = s.read(&mut buf).unwrap();
                assert!(n > 0);
                asked.extend_from_slice(&buf[..n]);
            }
            let body = r#"{"tag_name":"v0.9.1","assets":[]}"#;
            write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            String::from_utf8(asked).unwrap()
        });
        assert_eq!(fetch(&api).unwrap(), release("0.9.1"));
        let asked = server.join().unwrap().to_lowercase();
        assert!(asked.starts_with(&format!(
            "get /repos/{}/releases/latest http",
            REPO.to_lowercase()
        )));
        assert!(asked.contains("user-agent: abyssalcdg\r\n"), "{asked}");
        assert!(!asked.contains(CURRENT) && !asked.contains("cookie"));
    }

    /// Asks the real GitHub: `cargo test the_real_answer -- --ignored`.
    #[test]
    #[ignore]
    fn the_real_answer() {
        let r = fetch(API).unwrap();
        println!("{r:?} {:?}", r.download_url());
        assert!(parse(&r.version).is_some());
    }
}
