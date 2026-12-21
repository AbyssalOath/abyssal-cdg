//! The loudness report (Host settings, Playback): how loud the library's
//! songs really are, and what volume leveling does to each. Its main use is
//! to show which quiet songs leveling can't bring all the way up.
//!
//! Songs are read whole, so it works in the background, a few at a time, and
//! waits while a song is on: a slow disk is the singer's then.

use super::library::SongFiles;
use super::loudness::{self, Reading};
use super::worker::{LibraryIndex, Song};
use egui::RichText;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Duration;

/// In a bigger library, this many songs from all over it are enough to tell.
const SAMPLE: usize = 200;
/// Songs read at once (each takes tens of megabytes meanwhile).
const THREADS: usize = 3;
/// A difference smaller than this can't be heard, in dB.
const SAME: f32 = 1.0;
/// Songs this far under the others are plainly quieter, in dB.
const PLAIN: f32 = 3.0;

#[derive(Clone, Debug)]
struct Line {
    number: u32,
    artist: String,
    title: String,
    kind: String,
    result: Result<Reading, String>,
}

struct Running {
    rx: Receiver<Line>,
    total: usize,
    stop: Arc<AtomicBool>,
    hold: Arc<AtomicBool>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub struct LoudReport {
    running: Option<Running>,
    /// What's measured so far, by song number.
    lines: Vec<Line>,
    /// The songs there were to choose from.
    library: usize,
    note: Option<String>,
    singing: bool,
}

/// `n` songs spread evenly over `all`.
fn spread<T>(all: Vec<T>, n: usize) -> Vec<T> {
    let len = all.len();
    if len <= n {
        return all;
    }
    // The `k`th is at k * len / n.
    all.into_iter()
        .enumerate()
        .filter(|(i, _)| (i * n).div_ceil(len) * len / n == *i)
        .map(|(_, t)| t)
        .collect()
}

/// The songs measured, by what leveling does to them.
#[derive(Debug, Default, PartialEq)]
struct Summary {
    /// How loud they are, in LUFS: the quietest, the middle one, the loudest.
    range: [f32; 3],
    measured: usize,
    failed: usize,
    down: usize,
    same: usize,
    up: usize,
    /// Turned up, with their loudest moments softened.
    softened: usize,
    /// Still quieter than the others afterwards: a little, and plainly.
    bit_quiet: usize,
    quiet: usize,
}

fn summary(lines: &[Line], soften: bool) -> Summary {
    let mut s = Summary::default();
    let mut louds = Vec::new();
    for l in lines {
        let Some((r, loud)) = l.result.as_ref().ok().and_then(|r| Some((r, r.loud?))) else {
            s.failed += 1;
            continue;
        };
        louds.push(loud);
        let n = match (r.short(soften), r.level.up(soften)) {
            (short, _) if short >= PLAIN => &mut s.quiet,
            (short, _) if short >= SAME => &mut s.bit_quiet,
            (_, db) if db <= -SAME => &mut s.down,
            _ if r.level.softened(soften) => &mut s.softened,
            (_, db) if db >= SAME => &mut s.up,
            _ => &mut s.same,
        };
        *n += 1;
    }
    louds.sort_by(f32::total_cmp);
    s.measured = louds.len();
    if let (Some(first), Some(last)) = (louds.first(), louds.last()) {
        s.range = [*first, louds[louds.len() / 2], *last];
    }
    s
}

fn csv(lines: &[Line], soften: bool) -> String {
    let mut out = String::from(
        "Number,Artist,Title,Type,Loudness (LUFS),Leveling (dB),Softened,Still too quiet by (dB),Problem\r\n",
    );
    for l in lines {
        let cell = super::asks::csv_cell;
        let softened = l.result.as_ref().is_ok_and(|r| r.level.softened(soften));
        let softened = if softened { "yes" } else { "" };
        let (loud, db, short, problem) = match &l.result {
            Ok(r) => match r.loud {
                Some(loud) => (
                    format!("{loud:.1}"),
                    format!("{:.1}", r.level.up(soften)),
                    format!("{:.1}", r.short(soften)),
                    "",
                ),
                None => (String::new(), String::new(), String::new(), "silent"),
            },
            Err(e) => (String::new(), String::new(), String::new(), e.as_str()),
        };
        out.push_str(&format!(
            "{},{},{},{},{loud},{db},{softened},{short},{}\r\n",
            l.number,
            cell(&l.artist),
            cell(&l.title),
            cell(&l.kind),
            cell(problem),
        ));
    }
    out
}

fn measure(files: &SongFiles) -> Result<Reading, String> {
    std::panic::catch_unwind(|| {
        let (audio, channels, rate) = super::player::load_audio(files)?;
        Ok(loudness::read(&audio, channels, rate))
    })
    .unwrap_or_else(|_| Err("reading the file crashed".into()))
}

impl LoudReport {
    /// Every frame of Host mode. `singing`: a song is on or about to be.
    pub fn tick(&mut self, singing: bool) {
        self.singing = singing;
        let Some(run) = &self.running else { return };
        run.hold.store(singing, Ordering::Relaxed);
        self.lines.extend(run.rx.try_iter());
        if self.lines.len() >= run.total {
            self.running = None;
            self.lines.sort_by_key(|l| l.number);
        }
    }

    fn start(&mut self, ctx: &egui::Context, songs: Vec<Song>, library: usize) {
        self.lines.clear();
        self.note = None;
        self.library = library;
        let (tx, rx) = channel();
        let stop = Arc::<AtomicBool>::default();
        let hold = Arc::new(AtomicBool::new(self.singing));
        self.running = Some(Running {
            rx,
            total: songs.len(),
            stop: stop.clone(),
            hold: hold.clone(),
        });
        let (songs, next) = (Arc::new(songs), Arc::new(AtomicUsize::new(0)));
        for _ in 0..THREADS {
            let (songs, next, tx) = (songs.clone(), next.clone(), tx.clone());
            let (stop, hold, ctx) = (stop.clone(), hold.clone(), ctx.clone());
            let work = move || loop {
                while hold.load(Ordering::Relaxed) && !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(200));
                }
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(s) = songs.get(i).filter(|_| !stop.load(Ordering::Relaxed)) else {
                    return;
                };
                let line = Line {
                    number: s.number,
                    artist: s.artist.clone(),
                    title: s.title.clone(),
                    kind: s.files.label(),
                    result: measure(&s.files),
                };
                if tx.send(line).is_err() {
                    return;
                }
                ctx.request_repaint();
            };
            let thread = std::thread::Builder::new().name("host-loudness".into());
            if let Err(e) = thread.spawn(work) {
                self.running = None;
                self.note = Some(format!("Couldn't start: {e}"));
                return;
            }
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, library: Option<&LibraryIndex>, soften: bool) {
        ui.add_space(8.0);
        ui.strong("How loud are your songs?");
        if let Some(run) = &self.running {
            let (done, total) = (self.lines.len(), run.total);
            let held = run.hold.load(Ordering::Relaxed);
            let mut stop = false;
            ui.horizontal(|ui| {
                let bar = egui::ProgressBar::new(done as f32 / total.max(1) as f32);
                ui.add(bar.desired_width(200.0).text(format!("{done} of {total}")));
                stop = ui.button("Stop").clicked();
                if held {
                    ui.label(RichText::new("Waiting for the song to end").weak());
                }
            });
            if stop {
                self.running = None;
                self.lines.sort_by_key(|l| l.number);
            }
        } else {
            let songs = || {
                let all = library.iter().flat_map(|l| &l.songs);
                all.filter(|s| s.files.playable())
            };
            let n = songs().count();
            ui.label(
                RichText::new(
                    "Listens through your songs, silently, and tells you which ones volume \
                     leveling can't make as loud as the rest. It waits while someone sings.",
                )
                .weak(),
            );
            let mut take = None;
            ui.horizontal(|ui| {
                if n > SAMPLE {
                    let b = ui.button(format!("Check {SAMPLE} songs"));
                    let tip = "From all over your library: enough to tell how it is.";
                    if b.on_hover_text(tip).clicked() {
                        take = Some(SAMPLE);
                    }
                }
                let b = egui::Button::new(format!("Check all {n}"));
                let r = ui
                    .add_enabled(n > 0, b)
                    .on_disabled_hover_text("Add a karaoke folder first.");
                let r = match n > SAMPLE {
                    true => {
                        r.on_hover_text("This can take a while with a big library or a slow drive.")
                    }
                    false => r,
                };
                if r.clicked() {
                    take = Some(n);
                }
            });
            if let Some(take) = take {
                let songs = spread(songs().collect(), take);
                self.start(ui.ctx(), songs.into_iter().cloned().collect(), n);
            }
        }
        if !self.lines.is_empty() {
            self.results(ui, soften);
        }
        if let Some(n) = &self.note {
            ui.label(RichText::new(n).small());
        }
    }

    fn results(&mut self, ui: &mut egui::Ui, soften: bool) {
        let s = summary(&self.lines, soften);
        if s.measured > 0 {
            let [low, middle, high] = s.range;
            ui.label(format!(
                "Measured {} of {} songs. In their files they go from {low:.0} to {high:.0} \
                 LUFS, most around {middle:.0} (closer to 0 is louder). Leveling aims for {:.0}.",
                s.measured,
                self.library,
                loudness::TARGET
            ));
            egui::Grid::new("loudness_report").show(ui, |ui| {
                for (n, what) in [
                    (s.down, "turned down to match"),
                    (s.same, "about right as they are"),
                    (s.up, "turned up to match"),
                    (s.softened, "turned up, loudest moments softened"),
                    (s.bit_quiet, "still a bit quieter (1 to 3 dB)"),
                    (s.quiet, "still plainly quieter (3 dB or more)"),
                ] {
                    let pct = n as f32 * 100.0 / s.measured as f32;
                    ui.label(RichText::new(n.to_string()).strong());
                    ui.label(RichText::new(format!("{pct:.0}%")).weak());
                    ui.label(what);
                    ui.end_row();
                }
            });
        }
        if s.failed > 0 {
            ui.label(format!("{} couldn't be measured.", s.failed));
        }
        let mut quiet: Vec<(f32, &Line)> = self
            .lines
            .iter()
            .filter_map(|l| Some((l.result.as_ref().ok()?.short(soften), l)))
            .filter(|(short, _)| *short >= SAME)
            .collect();
        quiet.sort_by(|a, b| b.0.total_cmp(&a.0));
        if !quiet.is_empty() {
            egui::CollapsingHeader::new("The quiet ones")
                .id_salt("loudness_quiet")
                .show(ui, |ui| {
                    for (short, l) in quiet.iter().take(50) {
                        ui.label(format!("{short:.0} dB under: {} - {}", l.artist, l.title));
                    }
                    if quiet.len() > 50 {
                        ui.label(format!(
                            "…and {} more, in the saved report.",
                            quiet.len() - 50
                        ));
                    }
                });
        }
        let save = ui
            .add_enabled(self.running.is_none(), egui::Button::new("Save report…"))
            .on_hover_text("Every song measured, as a spreadsheet (CSV).");
        if save.clicked() {
            if let Some(path) = rfd::FileDialog::new()
                .set_file_name("song loudness.csv")
                .add_filter("CSV (spreadsheet)", &["csv"])
                .save_file()
            {
                self.note = Some(match std::fs::write(&path, csv(&self.lines, soften)) {
                    Ok(()) => format!("Saved {}.", path.display()),
                    Err(e) => format!("Couldn't save it: {e}"),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::library::tests::TempDir;
    use crate::host::loudness::Level;

    fn line(number: u32, loud: f32, db: f32) -> Line {
        Line {
            number,
            artist: "=Artist".into(),
            title: "One, two".into(),
            kind: "MP4".into(),
            result: Ok(Reading {
                loud: Some(loud),
                level: Level { db, room: 6.0 },
            }),
        }
    }

    #[test]
    fn a_sample_comes_from_all_over() {
        assert_eq!(spread(vec![1, 2, 3], 5), [1, 2, 3]);
        for len in [201, 399, 400, 1234, 20_000] {
            let s = spread((0..len).collect(), 200);
            assert_eq!(s.len(), 200, "{len}");
            assert!(s[0] == 0 && s[199] >= len - len / 200 - 1);
        }
    }

    #[test]
    fn songs_are_sorted_by_what_leveling_does() {
        let mut lines = vec![
            line(1, -8.0, -6.0),
            line(2, -14.4, 0.4),
            line(3, -20.0, 6.0),
            line(4, -18.0, 2.0),
            line(5, -24.0, 1.0),
            line(7, -22.0, 8.0),
        ];
        lines.push(Line {
            result: Err("no, \"broken\"".into()),
            ..line(6, 0.0, 0.0)
        });
        let s = summary(&lines, true);
        assert_eq!(
            (s.down, s.same, s.up, s.softened, s.bit_quiet, s.quiet),
            (1, 1, 1, 1, 1, 1)
        );
        let off = summary(&lines, false);
        assert_eq!((off.softened, off.bit_quiet), (0, 2));
        assert_eq!((s.measured, s.failed), (6, 1));
        assert_eq!(s.range, [-24.0, -18.0, -8.0]);
        let csv = csv(&lines, true);
        let rows: Vec<&str> = csv.lines().collect();
        assert_eq!(rows.len(), 8);
        assert!(rows[5].ends_with(",-24.0,1.0,,9.0,\"\""), "{}", rows[5]);
        assert!(!csv.contains(",=Artist") && csv.contains("\"One, two\""));
        assert_eq!(summary(&[], true), Summary::default());
    }

    #[test]
    fn measures_in_the_background_and_waits_for_singers() {
        let d = TempDir::new("loud-report");
        // A quiet tone with one loud click: it can't be turned up.
        let mut wav = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
        let n = 44_100 * 2u32;
        wav.extend(44_100u32.to_le_bytes());
        wav.extend(88_200u32.to_le_bytes());
        wav.extend([2, 0, 16, 0]);
        wav.extend(b"data");
        wav.extend((n * 2).to_le_bytes());
        for i in 0..n {
            let x = (i as f32 * 0.14).sin() * 1000.0;
            let x = if i == 9 { i16::MAX } else { x as i16 };
            wav.extend(x.to_le_bytes());
        }
        let len = wav.len() as u32 - 8;
        wav[4..8].copy_from_slice(&len.to_le_bytes());
        let song = |number, audio| {
            let files = SongFiles {
                cdg: Some(d.file("a.cdg", b"")),
                audio: Some(audio),
                ..Default::default()
            };
            Song {
                number,
                ..crate::host::to_editor::tests::song(files, "A", "B")
            }
        };
        let songs = vec![
            song(2, d.file("a.wav", &wav)),
            song(1, d.file("b.wav", b"junk")),
        ];
        let mut r = LoudReport::default();
        r.tick(true);
        r.start(&egui::Context::default(), songs, 2);
        std::thread::sleep(Duration::from_millis(300));
        r.tick(true);
        assert!(r.running.is_some() && r.lines.is_empty());
        for _ in 0..500 {
            r.tick(false);
            if r.running.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(r.running.is_none());
        assert!(r.lines[0].number == 1 && r.lines[0].result.is_err());
        let short = r.lines[1].result.as_ref().unwrap().short(true);
        assert!(short > 5.0, "{short}");
    }
}
