//! Controlling the music app the host already has open - Spotify, Apple
//! Music, a browser tab - through the system's own media controls, as the
//! alternative to background music from local folders. No logins, no
//! accounts: Abyssal pauses whatever is playing when a karaoke song is about
//! to start (fading it out first where the system allows), and presses
//! play again on the same apps once nobody's up.
//!
//! It only ever touches apps that were playing when a song started, and
//! only resumes what it paused itself.
//!
//! | System  | Pause / play / next               | Fade                                   |
//! |---------|-----------------------------------|----------------------------------------|
//! | Linux   | MPRIS (D-Bus) - most players and browsers | the app's stream in the PulseAudio / PipeWire mixer (`pactl`), else MPRIS volume |
//! | Windows | System media controls (SMTC)      | the app's audio session volume (WASAPI) |
//! | macOS   | Spotify and Apple Music (AppleScript) | their own volume (AppleScript)     |
//!
//! Where an app's volume can't be reached it's simply paused, without a
//! fade. Everything runs on a thread of its own: system calls can be slow
//! (AppleScript especially) and the UI must never wait on them.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often the list of apps is refreshed while nothing else happens.
const REFRESH_EVERY: Duration = Duration::from_secs(3);
/// Volume steps during a fade.
const FADE_STEP: Duration = Duration::from_millis(60);

/// An app that can be controlled.
#[derive(Clone, Debug, PartialEq)]
pub struct AppRef {
    /// The system's id for it (D-Bus name, SMTC app id, bundle id).
    pub id: String,
    /// A name to show ("Spotify", "Firefox").
    pub name: String,
    pub playing: bool,
}

/// What the other-app controller is doing, for the UI and `night.rs`.
#[derive(Clone, Debug, Default)]
pub struct Status {
    /// Apps found on the last refresh.
    pub apps: Vec<AppRef>,
    /// Apps Abyssal paused (and will resume), by name.
    pub paused_by_us: Vec<String>,
    /// The last [`OtherApps::quiet`] request that has finished (faded and
    /// paused).
    pub quiet_done: u64,
    /// Why nothing can be controlled, if so (no D-Bus session, ...).
    pub problem: Option<String>,
}

/// One system's media controls.
trait Backend {
    fn apps(&mut self) -> Result<Vec<AppRef>, String>;
    fn pause(&mut self, id: &str);
    fn play(&mut self, id: &str);
    fn next(&mut self, id: &str);
    /// The app's current volume (0-1), if it can be changed. Remembers how
    /// to reach it for `set_volume`.
    fn volume(&mut self, id: &str) -> Option<f32>;
    fn set_volume(&mut self, id: &str, v: f32);
    /// The app's volume is a plain amplitude factor, so a fade needs a
    /// curve to sound even. False where the scale already follows
    /// loudness (the PulseAudio / PipeWire mixer is cubic).
    fn linear_volume(&self, _id: &str) -> bool {
        true
    }
}

enum Cmd {
    Quiet { seq: u64, fade: f32 },
    Resume { fade: f32 },
    Next,
    Shutdown,
}

pub struct OtherApps {
    tx: Sender<Cmd>,
    status: Arc<Mutex<Status>>,
    stop: Arc<AtomicBool>,
    seq: u64,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl OtherApps {
    pub fn start(repaint: Box<dyn Fn() + Send>) -> OtherApps {
        let (tx, rx) = channel();
        let status = Arc::new(Mutex::new(Status::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (t_status, t_stop) = (status.clone(), stop.clone());
        let thread = std::thread::Builder::new()
            .name("host-media-control".into())
            .spawn(move || {
                // Made on this thread: some system handles (COM on Windows)
                // belong to the thread that made them.
                match platform::backend() {
                    Ok(b) => Worker {
                        backend: b,
                        rx,
                        status: t_status,
                        stop: t_stop,
                        repaint,
                        paused: Vec::new(),
                        original: HashMap::new(),
                    }
                    .run(),
                    Err(e) => {
                        lock(&t_status).problem = Some(e);
                        repaint();
                        // Still answer requests, so nothing waits on us.
                        while let Ok(cmd) = rx.recv() {
                            match cmd {
                                Cmd::Quiet { seq, .. } => lock(&t_status).quiet_done = seq,
                                Cmd::Shutdown => return,
                                _ => {}
                            }
                        }
                    }
                }
            })
            .ok();
        OtherApps {
            tx,
            status,
            stop,
            seq: 0,
            thread,
        }
    }

    pub fn status(&self) -> Status {
        lock(&self.status).clone()
    }

    /// Fades out and pauses every app that's playing. Returns a number to
    /// compare with [`Status::quiet_done`] to know when it's done.
    pub fn quiet(&mut self, fade_secs: f32) -> u64 {
        self.seq += 1;
        let _ = self.tx.send(Cmd::Quiet {
            seq: self.seq,
            fade: fade_secs,
        });
        self.seq
    }

    /// Plays (fading in) the apps Abyssal paused.
    pub fn resume(&self, fade_secs: f32) {
        let _ = self.tx.send(Cmd::Resume { fade: fade_secs });
    }

    /// Next track in the app that's playing.
    pub fn next(&self) {
        let _ = self.tx.send(Cmd::Next);
    }
}

impl Drop for OtherApps {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.tx.send(Cmd::Shutdown);
        if let Some(t) = self.thread.take() {
            let until = Instant::now() + Duration::from_secs(3);
            while !t.is_finished() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Worker {
    backend: Box<dyn Backend>,
    rx: Receiver<Cmd>,
    status: Arc<Mutex<Status>>,
    stop: Arc<AtomicBool>,
    repaint: Box<dyn Fn() + Send>,
    /// (id, name) of apps we paused.
    paused: Vec<(String, String)>,
    /// Volumes from before a fade, to go back to (kept across a fade-in
    /// that's interrupted by a new fade-out).
    original: HashMap<String, f32>,
}

/// How loud (0-1) a fade is at `t` on the app's own volume scale: a
/// linear ramp on a linear scale sounds like it drops off a cliff at the
/// end, so those get a curve.
fn curve(t: f32, linear_scale: bool) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if linear_scale {
        t * t
    } else {
        t
    }
}

impl Worker {
    fn run(mut self) {
        self.refresh();
        let mut pending: Option<Cmd> = None;
        loop {
            let cmd = match pending.take() {
                Some(c) => c,
                None => match self.rx.recv_timeout(REFRESH_EVERY) {
                    Ok(c) => c,
                    Err(RecvTimeoutError::Timeout) => {
                        self.refresh();
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                },
            };
            if self.stop.load(Ordering::SeqCst) {
                return;
            }
            pending = match cmd {
                Cmd::Quiet { seq, fade } => self.quiet(seq, fade),
                Cmd::Resume { fade } => self.resume(fade),
                Cmd::Next => {
                    if let Some(a) = lock(&self.status).apps.iter().find(|a| a.playing).cloned() {
                        self.backend.next(&a.id);
                    }
                    None
                }
                Cmd::Shutdown => return,
            };
            self.refresh();
        }
    }

    fn refresh(&mut self) {
        let apps = self.backend.apps();
        let mut st = lock(&self.status);
        match apps {
            Ok(a) => {
                st.apps = a;
                st.problem = None;
            }
            Err(e) => st.problem = Some(e),
        }
        st.paused_by_us = self.paused.iter().map(|(_, n)| n.clone()).collect();
        drop(st);
        (self.repaint)();
    }

    /// Runs a fade, calling `set(t)` with t going 0 -> 1. Stops early (and
    /// returns the command) if another request comes in.
    fn fade(&mut self, secs: f32, mut set: impl FnMut(&mut dyn Backend, f32)) -> Option<Cmd> {
        let start = Instant::now();
        loop {
            let t = start.elapsed().as_secs_f32() / secs.max(0.05);
            set(self.backend.as_mut(), t.min(1.0));
            if t >= 1.0 {
                return None;
            }
            std::thread::sleep(FADE_STEP);
            match self.rx.try_recv() {
                Ok(c) => return Some(c),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => return Some(Cmd::Shutdown),
            }
        }
    }

    fn quiet(&mut self, seq: u64, fade: f32) -> Option<Cmd> {
        let playing: Vec<AppRef> = self
            .backend
            .apps()
            .unwrap_or_default()
            .into_iter()
            .filter(|a| a.playing)
            .collect();
        // Fade from where each one is now; remember where it started.
        let mut fading = Vec::new();
        for a in &playing {
            if let Some(now) = self.backend.volume(&a.id) {
                let orig = *self.original.entry(a.id.clone()).or_insert(now);
                let lin = self.backend.linear_volume(&a.id);
                fading.push((a.id.clone(), now, orig, lin));
            }
        }
        let interrupted = if fading.is_empty() {
            None
        } else {
            self.fade(fade, |b, t| {
                for (id, from, _, lin) in &fading {
                    b.set_volume(id, from * curve(1.0 - t, *lin));
                }
            })
        };
        for a in &playing {
            self.backend.pause(&a.id);
            if !self.paused.iter().any(|(id, _)| *id == a.id) {
                self.paused.push((a.id.clone(), a.name.clone()));
            }
        }
        // Paused now: put the volume back, so the app isn't left silent if
        // someone presses play in it themselves.
        for (id, _, orig, _) in &fading {
            self.backend.set_volume(id, *orig);
        }
        lock(&self.status).quiet_done = seq;
        (self.repaint)();
        interrupted
    }

    fn resume(&mut self, fade: f32) -> Option<Cmd> {
        let apps = self.backend.apps().unwrap_or_default();
        let to_play: Vec<(String, String)> = std::mem::take(&mut self.paused)
            .into_iter()
            .filter(|(id, _)| apps.iter().any(|a| a.id == *id))
            .collect();
        let mut fading = Vec::new();
        for (id, _) in &to_play {
            let now = self.backend.volume(id);
            // From before the fade-out; the app's stream may be closed
            // while it's paused (then `now` is None).
            if let Some(orig) = self.original.get(id).copied().or(now) {
                self.backend.set_volume(id, 0.0);
                let lin = self.backend.linear_volume(id);
                fading.push((id.clone(), orig, lin));
            }
            self.backend.play(id);
        }
        lock(&self.status).paused_by_us.clear();
        let interrupted = if fading.is_empty() {
            None
        } else {
            self.fade(fade, |b, t| {
                for (id, to, lin) in &fading {
                    b.set_volume(id, to * curve(t, *lin));
                }
            })
        };
        if interrupted.is_none() {
            // Fully back: forget the old volumes (the user may change them).
            for (id, _, _) in &fading {
                self.original.remove(id);
            }
        }
        interrupted
    }
}

/// Both names refer to the same app ("Mozilla Firefox" / "firefox",
/// "Spotify.exe" / "spotify"): one contains the other once both are
/// lowercased letters and digits only.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn names_match(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        let s = s.to_lowercase();
        let s = s.strip_suffix(".exe").unwrap_or(&s).to_string();
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
    };
    let (a, b) = (norm(a), norm(b));
    a.len() >= 3 && b.len() >= 3 && (a.contains(&b) || b.contains(&a))
}

/// A stream in the PulseAudio / PipeWire mixer.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Clone, Debug, PartialEq)]
pub struct SinkInput {
    pub index: u32,
    pub pid: Option<u32>,
    /// Application name and binary, for matching by name.
    pub names: Vec<String>,
    pub volume: f32,
}

/// Reads `pactl -f json list sink-inputs`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn parse_pactl(json: &str) -> Vec<SinkInput> {
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(json)
    else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|it| {
            let index = it.get("index")?.as_u64()? as u32;
            let props = it.get("properties");
            let prop = |k: &str| {
                props
                    .and_then(|p| p.get(k))
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
            };
            let pid = prop("application.process.id").and_then(|p| p.parse().ok());
            let names = ["application.name", "application.process.binary"]
                .iter()
                .filter_map(|k| prop(k))
                .collect();
            let volume = it
                .get("volume")
                .and_then(|v| v.as_object())
                .and_then(|o| o.values().next())
                .and_then(|ch| ch.get("value"))
                .and_then(|v| v.as_u64())
                .map(|v| v as f32 / 65536.0)
                .unwrap_or(1.0);
            Some(SinkInput {
                index,
                pid,
                names,
                volume,
            })
        })
        .collect()
}

/// macOS said no: the user chose Don't Allow when it asked.
#[cfg(any(target_os = "macos", test))]
fn osa_refused(error: &str) -> bool {
    error.contains("-1743")
}

/// AppleScript's answer to `player state as string`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn osa_is_playing(answer: &str) -> bool {
    answer.trim().eq_ignore_ascii_case("playing")
}

#[cfg(target_os = "linux")]
mod platform {
    //! MPRIS over D-Bus for control; the PulseAudio / PipeWire mixer for
    //! fading (MPRIS volume as a fallback - Spotify ignores it).
    use super::{names_match, parse_pactl, AppRef, Backend};
    use std::collections::HashMap;
    use std::process::Command;
    use zbus::blocking::{fdo::DBusProxy, Connection};
    use zbus::names::BusName;
    use zbus::zvariant::{OwnedValue, Value};

    const PREFIX: &str = "org.mpris.MediaPlayer2.";
    const PATH: &str = "/org/mpris/MediaPlayer2";
    const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

    enum Vol {
        /// The app's streams in the mixer, found by process or name. Looked
        /// up again at every step: many players (browsers especially) close
        /// their stream while paused and open a new one on play.
        Mixer {
            pid: Option<u32>,
            name: String,
        },
        Mpris,
    }

    pub struct Linux {
        conn: Connection,
        names: HashMap<String, String>,
        vol: HashMap<String, Vol>,
    }

    pub fn backend() -> Result<Box<dyn Backend>, String> {
        let conn = Connection::session().map_err(|e| format!("no D-Bus session ({e})"))?;
        Ok(Box::new(Linux {
            conn,
            names: HashMap::new(),
            vol: HashMap::new(),
        }))
    }

    impl Linux {
        fn get(&self, dest: &str, iface: &str, prop: &str) -> Option<OwnedValue> {
            let reply = self
                .conn
                .call_method(
                    Some(dest),
                    PATH,
                    Some("org.freedesktop.DBus.Properties"),
                    "Get",
                    &(iface, prop),
                )
                .ok()?;
            reply.body().deserialize::<OwnedValue>().ok()
        }

        fn call(&self, dest: &str, method: &str) {
            let _ = self
                .conn
                .call_method(Some(dest), PATH, Some(PLAYER), method, &());
        }

        fn pid(&self, dest: &str) -> Option<u32> {
            let dbus = DBusProxy::new(&self.conn).ok()?;
            let name = BusName::try_from(dest).ok()?;
            dbus.get_connection_unix_process_id(name).ok()
        }

        fn app_inputs(pid: Option<u32>, name: &str) -> Vec<super::SinkInput> {
            Self::mixer_inputs()
                .into_iter()
                .filter(|s| {
                    (pid.is_some() && s.pid == pid) || s.names.iter().any(|n| names_match(n, name))
                })
                .collect()
        }

        fn mixer_inputs() -> Vec<super::SinkInput> {
            Command::new("pactl")
                .args(["-f", "json", "list", "sink-inputs"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| parse_pactl(&String::from_utf8_lossy(&o.stdout)))
                .unwrap_or_default()
        }
    }

    impl Backend for Linux {
        fn apps(&mut self) -> Result<Vec<AppRef>, String> {
            let dbus = DBusProxy::new(&self.conn).map_err(|e| e.to_string())?;
            let names = dbus.list_names().map_err(|e| e.to_string())?;
            let mut out = Vec::new();
            for n in names {
                let id = n.as_str().to_string();
                if !id.starts_with(PREFIX) {
                    continue;
                }
                let status = self
                    .get(&id, PLAYER, "PlaybackStatus")
                    .and_then(|v| String::try_from(v).ok())
                    .unwrap_or_default();
                let name = match self.names.get(&id) {
                    Some(n) => n.clone(),
                    None => {
                        let n = self
                            .get(&id, "org.mpris.MediaPlayer2", "Identity")
                            .and_then(|v| String::try_from(v).ok())
                            .unwrap_or_else(|| {
                                let rest = &id[PREFIX.len()..];
                                rest.split('.').next().unwrap_or(rest).to_string()
                            });
                        self.names.insert(id.clone(), n.clone());
                        n
                    }
                };
                out.push(AppRef {
                    id,
                    name,
                    playing: status == "Playing",
                });
            }
            out.sort_by(|a, b| a.name.cmp(&b.name));
            Ok(out)
        }

        fn pause(&mut self, id: &str) {
            self.call(id, "Pause");
        }

        fn play(&mut self, id: &str) {
            self.call(id, "Play");
        }

        fn next(&mut self, id: &str) {
            self.call(id, "Next");
        }

        fn volume(&mut self, id: &str) -> Option<f32> {
            // The app's own stream in the mixer: by process, else by name.
            let pid = self.pid(id);
            let name = self.names.get(id).cloned().unwrap_or_default();
            if let Some(first) = Self::app_inputs(pid, &name).first() {
                self.vol.insert(id.to_string(), Vol::Mixer { pid, name });
                return Some(first.volume);
            }
            if matches!(self.vol.get(id), Some(Vol::Mixer { .. })) {
                // Its stream is closed while paused; it'll be back on play.
                return None;
            }
            let v = self
                .get(id, PLAYER, "Volume")
                .and_then(|v| f64::try_from(v).ok())?;
            self.vol.insert(id.to_string(), Vol::Mpris);
            Some(v as f32)
        }

        fn linear_volume(&self, id: &str) -> bool {
            !matches!(self.vol.get(id), Some(Vol::Mixer { .. }))
        }

        fn set_volume(&mut self, id: &str, v: f32) {
            match self.vol.get(id) {
                Some(Vol::Mixer { pid, name }) => {
                    let raw = (v.clamp(0.0, 1.5) * 65536.0) as u32;
                    for s in Self::app_inputs(*pid, name) {
                        let _ = Command::new("pactl")
                            .args([
                                "set-sink-input-volume",
                                &s.index.to_string(),
                                &raw.to_string(),
                            ])
                            .output();
                    }
                }
                Some(Vol::Mpris) => {
                    let _ = self.conn.call_method(
                        Some(id),
                        PATH,
                        Some("org.freedesktop.DBus.Properties"),
                        "Set",
                        &(PLAYER, "Volume", Value::from(v as f64)),
                    );
                }
                None => {}
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    //! The system media transport controls (what the volume flyout's media
    //! card uses) for control; WASAPI audio sessions for each app's volume.
    use super::{names_match, AppRef, Backend};
    use std::collections::HashMap;
    use windows::core::{Interface, HSTRING, PWSTR};
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
    };
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Media::Audio::{
        eRender, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
        ISimpleAudioVolume, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    pub struct Win {
        manager: Manager,
        vols: HashMap<String, Vec<ISimpleAudioVolume>>,
    }

    pub fn backend() -> Result<Box<dyn Backend>, String> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let manager = Manager::RequestAsync()
            .and_then(|op| op.get())
            .map_err(|e| format!("system media controls unavailable ({e})"))?;
        Ok(Box::new(Win {
            manager,
            vols: HashMap::new(),
        }))
    }

    fn exe_name(pid: u32) -> Option<String> {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                h,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            );
            let _ = CloseHandle(h);
            ok.ok()?;
            let path = String::from_utf16_lossy(&buf[..len as usize]);
            path.rsplit('\\').next().map(str::to_string)
        }
    }

    /// Every app's audio session on every active output, with its exe name.
    fn sessions() -> Vec<(String, ISimpleAudioVolume)> {
        let mut out = Vec::new();
        unsafe {
            let Ok(en): windows::core::Result<IMMDeviceEnumerator> =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            else {
                return out;
            };
            let Ok(devices) = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
                return out;
            };
            let n = devices.GetCount().unwrap_or(0);
            for d in 0..n {
                let Ok(dev) = devices.Item(d) else { continue };
                let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                    continue;
                };
                let Ok(list) = mgr.GetSessionEnumerator() else {
                    continue;
                };
                for i in 0..list.GetCount().unwrap_or(0) {
                    let Ok(ctl) = list.GetSession(i) else {
                        continue;
                    };
                    let Ok(ctl2) = ctl.cast::<IAudioSessionControl2>() else {
                        continue;
                    };
                    let Ok(pid) = ctl2.GetProcessId() else {
                        continue;
                    };
                    let (Some(exe), Ok(vol)) = (exe_name(pid), ctl.cast::<ISimpleAudioVolume>())
                    else {
                        continue;
                    };
                    out.push((exe, vol));
                }
            }
        }
        out
    }

    impl Win {
        fn session(&self, id: &str) -> Option<Session> {
            let list = self.manager.GetSessions().ok()?;
            (0..list.Size().ok()?)
                .filter_map(|i| list.GetAt(i).ok())
                .find(|s| {
                    s.SourceAppUserModelId()
                        .map(|a| a.to_string())
                        .ok()
                        .as_deref()
                        == Some(id)
                })
        }
    }

    /// "Spotify.exe", "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify",
    /// "Chrome", "MSEdge" -> a short name.
    fn app_name(aumid: &str) -> String {
        let s = aumid.rsplit('!').next().unwrap_or(aumid);
        let s = s.strip_suffix(".exe").unwrap_or(s);
        if s.eq_ignore_ascii_case("app") {
            // Store apps often end in "!App": use the package name.
            let pkg = aumid.split('_').next().unwrap_or(aumid);
            return pkg.rsplit('.').next().unwrap_or(pkg).to_string();
        }
        s.to_string()
    }

    impl Backend for Win {
        fn apps(&mut self) -> Result<Vec<AppRef>, String> {
            let list = self.manager.GetSessions().map_err(|e| e.to_string())?;
            let mut out = Vec::new();
            for i in 0..list.Size().map_err(|e| e.to_string())? {
                let Ok(s) = list.GetAt(i) else { continue };
                let Ok(id) = s.SourceAppUserModelId().map(|h: HSTRING| h.to_string()) else {
                    continue;
                };
                let playing = s
                    .GetPlaybackInfo()
                    .and_then(|p| p.PlaybackStatus())
                    .map(|st| st == PlaybackStatus::Playing)
                    .unwrap_or(false);
                out.push(AppRef {
                    name: app_name(&id),
                    id,
                    playing,
                });
            }
            Ok(out)
        }

        fn pause(&mut self, id: &str) {
            if let Some(s) = self.session(id) {
                let _ = s.TryPauseAsync().and_then(|op| op.get());
            }
        }

        fn play(&mut self, id: &str) {
            if let Some(s) = self.session(id) {
                let _ = s.TryPlayAsync().and_then(|op| op.get());
            }
        }

        fn next(&mut self, id: &str) {
            if let Some(s) = self.session(id) {
                let _ = s.TrySkipNextAsync().and_then(|op| op.get());
            }
        }

        fn volume(&mut self, id: &str) -> Option<f32> {
            let vols: Vec<ISimpleAudioVolume> = sessions()
                .into_iter()
                .filter(|(exe, _)| names_match(exe, id) || names_match(exe, &app_name(id)))
                .map(|(_, v)| v)
                .collect();
            let v = unsafe { vols.first()?.GetMasterVolume().ok()? };
            self.vols.insert(id.to_string(), vols);
            Some(v)
        }

        fn set_volume(&mut self, id: &str, v: f32) {
            if let Some(vols) = self.vols.get(id) {
                for vol in vols {
                    unsafe {
                        let _ = vol.SetMasterVolume(v.clamp(0.0, 1.0), std::ptr::null());
                    }
                }
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    //! macOS has no public way to control other apps' playback in general;
    //! Spotify and Apple Music both take AppleScript, volume included. The
    //! first use asks the user to allow Abyssal to control them.
    use super::{osa_is_playing, osa_refused, AppRef, Backend};
    use std::process::Command;

    const APPS: [(&str, &str); 2] = [
        ("com.spotify.client", "Spotify"),
        ("com.apple.Music", "Music"),
    ];

    pub struct Mac;

    pub fn backend() -> Result<Box<dyn Backend>, String> {
        Ok(Box::new(Mac))
    }

    /// What the script says, or its error.
    fn run(script: &str) -> Result<String, String> {
        let out = Command::new("osascript")
            .args(["-e", script])
            .output()
            .map_err(|e| e.to_string())?;
        let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
        if out.status.success() {
            Ok(text(&out.stdout))
        } else {
            Err(text(&out.stderr))
        }
    }

    fn osa(script: &str) -> Option<String> {
        run(script).ok()
    }

    fn tell(id: &str, what: &str) -> Option<String> {
        osa(&format!("tell application id \"{id}\" to {what}"))
    }

    impl Backend for Mac {
        fn apps(&mut self) -> Result<Vec<AppRef>, String> {
            let mut out = Vec::new();
            let mut refused = None;
            for (id, name) in APPS {
                // "is running" doesn't launch the app (a plain "tell" would).
                if osa(&format!("application id \"{id}\" is running")).as_deref() != Some("true") {
                    continue;
                }
                let state = run(&format!(
                    "tell application id \"{id}\" to player state as string"
                ));
                if state.as_ref().is_err_and(|e| osa_refused(e)) {
                    refused = Some(name);
                    continue;
                }
                let playing = state.is_ok_and(|s| osa_is_playing(&s));
                out.push(AppRef {
                    id: id.to_string(),
                    name: name.to_string(),
                    playing,
                });
            }
            match refused {
                Some(name) if out.is_empty() => Err(format!(
                    "macOS isn't letting Abyssal control {name}. Allow it in System Settings → \
                     Privacy & Security → Automation."
                )),
                _ => Ok(out),
            }
        }

        fn pause(&mut self, id: &str) {
            tell(id, "pause");
        }

        fn play(&mut self, id: &str) {
            tell(id, "play");
        }

        fn next(&mut self, id: &str) {
            tell(id, "next track");
        }

        fn volume(&mut self, id: &str) -> Option<f32> {
            tell(id, "sound volume")?
                .parse::<f32>()
                .ok()
                .map(|v| v / 100.0)
        }

        fn linear_volume(&self, _id: &str) -> bool {
            // Their volume sliders already follow loudness.
            false
        }

        fn set_volume(&mut self, id: &str, v: f32) {
            let n = (v.clamp(0.0, 1.0) * 100.0).round() as u32;
            tell(id, &format!("set sound volume to {n}"));
        }
    }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
mod platform {
    pub fn backend() -> Result<Box<dyn super::Backend>, String> {
        Err("not available on this system".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_names_match_across_systems() {
        assert!(names_match("Mozilla Firefox", "firefox"));
        assert!(names_match("Spotify.exe", "spotify"));
        assert!(names_match(
            "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify",
            "Spotify.exe"
        ));
        assert!(names_match("MSEdge", "msedge.exe"));
        assert!(!names_match("Discord", "Spotify"));
        assert!(!names_match("", "x"), "empty never matches everything");
    }

    #[test]
    fn reads_the_mixer() {
        let json = r#"[{"index":42,"properties":{"application.name":"Spotify","application.process.id":"1234","application.process.binary":"spotify"},
            "volume":{"front-left":{"value":32768,"value_percent":"50%"},"front-right":{"value":32768}}},
            {"index":7,"properties":{"application.name":"Firefox"},"volume":{}}]"#;
        let v = parse_pactl(json);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].index, 42);
        assert_eq!(v[0].pid, Some(1234));
        assert!((v[0].volume - 0.5).abs() < 0.01);
        assert_eq!(v[1].volume, 1.0);
        assert!(parse_pactl("not json").is_empty());
    }

    #[test]
    fn applescript_states() {
        assert!(osa_is_playing("playing\n"));
        assert!(!osa_is_playing("paused"));
        assert!(!osa_is_playing("stopped"));
        assert!(osa_refused(
            "execution error: Not authorized to send Apple events to Spotify. (-1743)"
        ));
        assert!(!osa_refused(
            "execution error: Application isn’t running. (-600)"
        ));
    }

    /// A fake backend: checks the fade / pause / resume sequence without
    /// any real app.
    #[derive(Default)]
    struct FakeState {
        playing: bool,
        volume: f32,
        log: Vec<String>,
        lowest_while_playing: f32,
    }

    struct Fake(Arc<Mutex<FakeState>>);

    impl Backend for Fake {
        fn apps(&mut self) -> Result<Vec<AppRef>, String> {
            Ok(vec![AppRef {
                id: "fake".into(),
                name: "Fake Player".into(),
                playing: lock(&self.0).playing,
            }])
        }
        fn pause(&mut self, _: &str) {
            let mut s = lock(&self.0);
            s.playing = false;
            s.log.push("pause".into());
        }
        fn play(&mut self, _: &str) {
            let mut s = lock(&self.0);
            s.playing = true;
            s.log.push("play".into());
        }
        fn next(&mut self, _: &str) {
            lock(&self.0).log.push("next".into());
        }
        fn volume(&mut self, _: &str) -> Option<f32> {
            Some(lock(&self.0).volume)
        }
        fn set_volume(&mut self, _: &str, v: f32) {
            let mut s = lock(&self.0);
            s.volume = v;
            if s.playing {
                s.lowest_while_playing = s.lowest_while_playing.min(v);
            }
        }
    }

    fn worker(state: &Arc<Mutex<FakeState>>) -> (Worker, Sender<Cmd>) {
        let (tx, rx) = channel();
        (
            Worker {
                backend: Box::new(Fake(state.clone())),
                rx,
                status: Arc::new(Mutex::new(Status::default())),
                stop: Arc::new(AtomicBool::new(false)),
                repaint: Box::new(|| {}),
                paused: Vec::new(),
                original: HashMap::new(),
            },
            tx,
        )
    }

    #[test]
    fn fades_out_pauses_and_comes_back_at_the_same_volume() {
        let state = Arc::new(Mutex::new(FakeState {
            playing: true,
            volume: 0.8,
            lowest_while_playing: 1.0,
            ..Default::default()
        }));
        let (mut w, _tx) = worker(&state);
        assert!(w.quiet(1, 0.2).is_none());
        {
            let s = lock(&state);
            assert!(!s.playing, "paused");
            assert!(
                s.lowest_while_playing < 0.01,
                "faded to silence before pausing"
            );
            assert!((s.volume - 0.8).abs() < 1e-6, "volume put back once paused");
        }
        assert_eq!(lock(&w.status).quiet_done, 1);
        assert_eq!(w.paused.len(), 1);
        assert!(w.resume(0.2).is_none());
        let s = lock(&state);
        assert!(s.playing);
        assert!((s.volume - 0.8).abs() < 1e-6, "back to where it was");
        assert_eq!(s.log, ["pause", "play"]);
    }

    #[test]
    fn only_resumes_what_it_paused() {
        let state = Arc::new(Mutex::new(FakeState {
            playing: false,
            volume: 1.0,
            ..Default::default()
        }));
        let (mut w, _tx) = worker(&state);
        w.quiet(1, 0.1);
        w.resume(0.1);
        assert!(
            lock(&state).log.is_empty(),
            "was paused by the user: left alone"
        );
    }

    #[test]
    fn a_new_singer_during_the_fade_in_keeps_the_original_volume() {
        let state = Arc::new(Mutex::new(FakeState {
            playing: true,
            volume: 0.6,
            lowest_while_playing: 1.0,
            ..Default::default()
        }));
        let (mut w, tx) = worker(&state);
        // As in the app: the controller keeps its end open throughout (a
        // closed channel means "shutting down", which ends a fade early).
        let _keep = tx.clone();
        w.quiet(1, 0.1);
        // A song starts again halfway through the fade back in.
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            let _ = tx.send(Cmd::Quiet { seq: 2, fade: 0.1 });
        });
        let next = w.resume(0.5);
        t.join().unwrap();
        let Some(Cmd::Quiet { seq, fade }) = next else {
            panic!("interrupted by the new request")
        };
        w.quiet(seq, fade);
        assert!(
            (lock(&state).volume - 0.6).abs() < 1e-6,
            "not the half-faded volume"
        );
        w.resume(0.1);
        assert!((lock(&state).volume - 0.6).abs() < 1e-6);
    }

    /// Against a real player on this computer: needs one playing that
    /// shows in the system's media controls, named in ABYSSAL_TEST_PLAYER.
    /// `cargo test --features host real_player -- --ignored`
    #[test]
    #[ignore]
    fn real_player_fades_pauses_and_comes_back() {
        let want = std::env::var("ABYSSAL_TEST_PLAYER").expect("ABYSSAL_TEST_PLAYER");
        let o = OtherApps::start(Box::new(|| {}));
        let mut o = o;
        let wait = |o: &OtherApps, what: &str, ok: &dyn Fn(&Status) -> bool| {
            let t = Instant::now();
            loop {
                let st = o.status();
                if ok(&st) {
                    return st;
                }
                assert!(t.elapsed() < Duration::from_secs(15), "{what}: {st:?}");
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        let playing = |name: &str, st: &Status| st.apps.iter().any(|a| a.name == name && a.playing);
        wait(&o, "found playing", &|st| playing(&want, st));
        let t = Instant::now();
        let seq = o.quiet(2.0);
        wait(&o, "quiet", &|st| st.quiet_done >= seq);
        eprintln!("quiet after {:.2?}", t.elapsed());
        assert!(t.elapsed() >= Duration::from_millis(1900), "faded first");
        let st = wait(&o, "paused", &|st| !playing(&want, st));
        assert_eq!(st.paused_by_us, std::slice::from_ref(&want));
        std::thread::sleep(Duration::from_secs(2));
        o.resume(2.0);
        wait(&o, "playing again", &|st| playing(&want, st));
        std::thread::sleep(Duration::from_millis(2500));
        eprintln!("done at {:.2?}", t.elapsed());
    }
}
