//! Double-click a karaoke file to play it: telling the system that
//! Abyssal opens them. Only when the user says yes (▶ Just play asks), and
//! **Stop** takes it all back.
//!
//! What it takes over is kept small on purpose:
//!
//! - `.cdg` files open in Abyssal when double-clicked (few other apps
//!   open them).
//! - Zips and videos only get **Open with → Abyssal**: most zips aren't
//!   karaoke, and the user's video player stays theirs.
//!
//! The installers don't do this (cargo-packager's would take over every
//! type it's given, with no question). The app does it, for this user
//! only, so it's the same for every installer (and the AppImage):
//!
//! - **Windows**: keys under `HKEY_CURRENT_USER\Software\Classes`, written
//!   with `reg.exe` (no administrator needed). A `.cdg` someone already
//!   chose an app for stays with that app; Abyssal is in its Open with.
//! - **Linux**: a `.desktop` file and a `.cdg` file type in
//!   `~/.local/share`, and `xdg-mime` makes it the app for `.cdg`.
//! - **Mac**: the app's `Info.plist` already lists the types (Open with);
//!   making it the app for `.cdg` is the Finder's **Get Info → Open with →
//!   Change All**, which the app explains.

use std::path::PathBuf;

/// Video types offered **Open with → Abyssal** (see `library::VIDEO_EXTS`).
const VIDEOS: &[&str] = &["mp4", "mkv", "webm", "avi", "mov", "m4v"];

/// The app to start: the AppImage itself when run from one (the program
/// inside it lives in a temporary folder), else this program.
pub fn program() -> Option<PathBuf> {
    if let Some(a) = std::env::var_os("APPIMAGE").filter(|a| !a.is_empty()) {
        return Some(PathBuf::from(a));
    }
    std::env::current_exe().ok()
}

/// What this system can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    /// Abyssal can switch it on and off itself.
    Switch,
    /// The user does it in the Finder (a Mac).
    Finder,
    None,
}

pub fn support() -> Support {
    if cfg!(any(windows, target_os = "linux")) {
        Support::Switch
    } else if cfg!(target_os = "macos") {
        Support::Finder
    } else {
        Support::None
    }
}

/// Switches it on (or off). `Err` says why it didn't work.
pub fn set(on: bool) -> Result<(), String> {
    let exe = program().ok_or("couldn't find where Abyssal is")?;
    #[cfg(windows)]
    {
        windows::apply(&exe, on)
    }
    #[cfg(target_os = "linux")]
    {
        let home = "couldn't find your home folder";
        linux::apply(
            &linux::data_home().ok_or(home)?,
            &linux::config_home().ok_or(home)?,
            &exe,
            on,
        )
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (exe, on);
        Err("this system does it in its own settings".into())
    }
}

/// Windows: the `reg.exe` commands. Pure, so they're tested anywhere.
#[cfg_attr(not(windows), allow(dead_code))]
pub mod windows {
    use super::VIDEOS;
    use std::path::Path;

    pub const PROG_ID: &str = "AbyssalCDG.Song";
    const CLASSES: &str = r"HKCU\Software\Classes";

    /// `"C:\…\abyssal-cdg.exe" "%1"`.
    pub fn command(exe: &Path) -> String {
        format!("\"{}\" \"%1\"", exe.display())
    }

    /// The `reg` commands (their arguments) to switch it on. `.cdg`'s own
    /// default is set separately, only when no other app has it.
    pub fn on_commands(exe: &Path) -> Vec<Vec<String>> {
        let s = |x: &str| x.to_string();
        let key = |sub: &str| format!(r"{CLASSES}\{sub}");
        let mut cmds = vec![
            vec![
                s("add"),
                key(PROG_ID),
                s("/ve"),
                s("/d"),
                s("Karaoke song"),
                s("/f"),
            ],
            vec![
                s("add"),
                key(&format!(r"{PROG_ID}\DefaultIcon")),
                s("/ve"),
                s("/d"),
                format!("\"{}\",0", exe.display()),
                s("/f"),
            ],
            vec![
                s("add"),
                key(&format!(r"{PROG_ID}\shell\open")),
                s("/ve"),
                s("/d"),
                s("Play in Abyssal"),
                s("/f"),
            ],
            vec![
                s("add"),
                key(&format!(r"{PROG_ID}\shell\open\command")),
                s("/ve"),
                s("/d"),
                command(exe),
                s("/f"),
            ],
        ];
        for ext in std::iter::once(&"cdg").chain(&["zip"]).chain(VIDEOS) {
            cmds.push(vec![
                s("add"),
                key(&format!(r".{ext}\OpenWithProgids")),
                s("/v"),
                s(PROG_ID),
                s("/t"),
                s("REG_NONE"),
                s("/f"),
            ]);
        }
        cmds
    }

    /// Makes Abyssal `.cdg`'s app (when nobody else is).
    pub fn cdg_default() -> Vec<String> {
        [
            "add",
            &format!(r"{CLASSES}\.cdg"),
            "/ve",
            "/d",
            PROG_ID,
            "/f",
        ]
        .map(str::to_string)
        .to_vec()
    }

    /// The `reg` commands to switch it off (any may fail: already gone).
    pub fn off_commands() -> Vec<Vec<String>> {
        let s = |x: &str| x.to_string();
        let mut cmds = vec![vec![s("delete"), format!(r"{CLASSES}\{PROG_ID}"), s("/f")]];
        for ext in std::iter::once(&"cdg").chain(&["zip"]).chain(VIDEOS) {
            cmds.push(vec![
                s("delete"),
                format!(r"{CLASSES}\.{ext}\OpenWithProgids"),
                s("/v"),
                s(PROG_ID),
                s("/f"),
            ]);
        }
        cmds
    }

    /// `.cdg`'s app as `reg query` printed it, if one is set.
    pub fn default_in(query_output: &str) -> Option<String> {
        query_output.lines().find_map(|l| {
            let mut parts = l.split_whitespace();
            // "(Default)", or its name in the system's language.
            let name = parts.next()?;
            let kind = parts.next()?;
            if !name.starts_with('(') || !kind.starts_with("REG_") {
                return None;
            }
            let value = parts.collect::<Vec<_>>().join(" ");
            (!value.is_empty()).then_some(value)
        })
    }

    #[cfg(windows)]
    fn reg(args: &[String]) -> std::io::Result<std::process::Output> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("reg")
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
    }

    #[cfg(windows)]
    pub fn apply(exe: &Path, on: bool) -> Result<(), String> {
        let query = |args: &[&str]| {
            reg(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        };
        let cdg = format!(r"{CLASSES}\.cdg");
        let current = query(&["query", cdg.as_str(), "/ve"]).and_then(|o| default_in(&o));
        if on {
            for c in on_commands(exe) {
                let out = reg(&c).map_err(|e| format!("couldn't run reg.exe ({e})"))?;
                if !out.status.success() {
                    return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
                }
            }
            if current.is_none() {
                let _ = reg(&cdg_default());
            }
        } else {
            for c in off_commands() {
                let _ = reg(&c);
            }
            if current.as_deref() == Some(PROG_ID) {
                let _ = reg(&["delete", cdg.as_str(), "/ve", "/f"].map(str::to_string));
            }
        }
        Ok(())
    }
}

/// Linux: the files written to `~/.local/share` and the tools run.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod linux {
    use std::path::{Path, PathBuf};

    pub const DESKTOP: &str = "abyssal-cdg-open.desktop";
    pub const MIME_FILE: &str = "abyssal-cdg.xml";
    pub const CDG_TYPE: &str = "application/x-cdg";

    fn video_types() -> &'static [&'static str] {
        &[
            "video/mp4",
            "video/x-matroska",
            "video/webm",
            "video/x-msvideo",
            "video/quicktime",
            "video/x-m4v",
        ]
    }

    pub fn data_home() -> Option<PathBuf> {
        std::env::var_os("XDG_DATA_HOME")
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
    }

    /// A path quoted for a `.desktop` file's `Exec=` line.
    fn exec_quoted(exe: &Path) -> String {
        let mut q = String::from("\"");
        for c in exe.display().to_string().chars() {
            match c {
                '"' | '`' | '$' | '\\' => {
                    q.push('\\');
                    q.push(c);
                }
                '%' => q.push_str("%%"),
                c => q.push(c),
            }
        }
        q.push('"');
        q
    }

    pub fn desktop_entry(exe: &Path) -> String {
        let mut types = vec![CDG_TYPE, "application/zip"];
        types.extend(video_types());
        format!(
            "[Desktop Entry]\nType=Application\nName=Abyssal CDG Creator\n\
             Comment=Play karaoke songs\nExec={} %F\nIcon=abyssal-cdg\nTerminal=false\n\
             NoDisplay=true\nMimeType={};\n",
            exec_quoted(exe),
            types.join(";")
        )
    }

    pub fn mime_xml() -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <mime-info xmlns=\"http://www.freedesktop.org/standards/shared-mime-info\">\n\
             \x20 <mime-type type=\"{CDG_TYPE}\">\n\
             \x20   <comment>CD+G karaoke graphics</comment>\n\
             \x20   <glob pattern=\"*.cdg\" case-sensitive=\"false\"/>\n\
             \x20 </mime-type>\n\
             </mime-info>\n"
        )
    }

    /// `mimeapps.list` with Abyssal as `.cdg`'s app (what `xdg-mime
    /// default` writes).
    pub fn with_us(mimeapps: &str) -> String {
        let line = format!("{CDG_TYPE}={DESKTOP};");
        let mut out = String::new();
        let mut in_defaults = false;
        let mut done = false;
        for l in without_us(mimeapps)
            .lines()
            .filter(|l| !l.starts_with(&format!("{CDG_TYPE}=")) || !in_defaults_line(mimeapps, l))
        {
            if l.starts_with('[') {
                if in_defaults && !done {
                    out.push_str(&line);
                    out.push('\n');
                    done = true;
                }
                in_defaults = l.trim() == "[Default Applications]";
            }
            out.push_str(l);
            out.push('\n');
        }
        if !done {
            if !in_defaults {
                out.push_str("[Default Applications]\n");
            }
            out.push_str(&line);
            out.push('\n');
        }
        out
    }

    /// Is `line` in the `[Default Applications]` part of `text`?
    fn in_defaults_line(text: &str, line: &str) -> bool {
        let mut section = "";
        for l in text.lines() {
            if l.starts_with('[') {
                section = l.trim();
            } else if l == line {
                return section == "[Default Applications]";
            }
        }
        false
    }

    /// `mimeapps.list` without Abyssal in it (for **Stop**).
    pub fn without_us(mimeapps: &str) -> String {
        let mut out = String::new();
        for line in mimeapps.lines() {
            let kept = match line.split_once('=') {
                Some((k, v)) if !line.starts_with('[') && v.contains(DESKTOP) => {
                    let rest: Vec<&str> = v
                        .split(';')
                        .filter(|a| !a.is_empty() && *a != DESKTOP)
                        .collect();
                    if rest.is_empty() {
                        None
                    } else {
                        Some(format!("{k}={};", rest.join(";")))
                    }
                }
                _ => Some(line.to_string()),
            };
            if let Some(l) = kept {
                out.push_str(&l);
                out.push('\n');
            }
        }
        out
    }

    fn run(cmd: &str, args: &[&str]) {
        let _ = std::process::Command::new(cmd)
            .args(args)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }

    pub fn config_home() -> Option<PathBuf> {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    }

    /// `config`: where `mimeapps.list` is (the user's settings folder).
    pub fn apply(data: &Path, config: &Path, exe: &Path, on: bool) -> Result<(), String> {
        let apps = data.join("applications");
        let mime = data.join("mime");
        let desktop = apps.join(DESKTOP);
        let types = mime.join("packages").join(MIME_FILE);
        let err = |e: std::io::Error| format!("couldn't write to {} ({e})", data.display());
        if on {
            std::fs::create_dir_all(&apps).map_err(err)?;
            std::fs::create_dir_all(types.parent().unwrap_or(&mime)).map_err(err)?;
            std::fs::write(&desktop, desktop_entry(exe)).map_err(err)?;
            std::fs::write(&types, mime_xml()).map_err(err)?;
        } else {
            let _ = std::fs::remove_file(&desktop);
            let _ = std::fs::remove_file(&types);
        }
        // Abyssal as `.cdg`'s app, or not any more.
        let list = config.join("mimeapps.list");
        let text = std::fs::read_to_string(&list).unwrap_or_default();
        let new = if on {
            with_us(&text)
        } else {
            without_us(&text)
        };
        if new != text {
            let _ = std::fs::create_dir_all(config);
            std::fs::write(&list, new)
                .map_err(|e| format!("couldn't write {} ({e})", list.display()))?;
        }
        run("update-mime-database", &[&mime.to_string_lossy()]);
        run("update-desktop-database", &[&apps.to_string_lossy()]);
        Ok(())
    }

    /// Is it on: our `.desktop` file is there.
    #[cfg(test)]
    pub fn is_on(data: &Path) -> bool {
        data.join("applications").join(DESKTOP).is_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn windows_registers_open_with_for_all_and_never_forces_cdg() {
        let exe = Path::new(r"C:\Program Files\Abyssal CDG Creator\abyssal-cdg.exe");
        let on = windows::on_commands(exe);
        let cmd = on
            .iter()
            .find(|c| c[1].ends_with(r"shell\open\command"))
            .unwrap();
        assert_eq!(
            cmd[4],
            r#""C:\Program Files\Abyssal CDG Creator\abyssal-cdg.exe" "%1""#
        );
        assert!(on
            .iter()
            .all(|c| c[1].starts_with(r"HKCU\Software\Classes\")));
        // Every type gets Open with; none gets its default changed here.
        for ext in [".cdg", ".zip", ".mp4", ".mkv"] {
            assert!(on
                .iter()
                .any(|c| c[1].ends_with(&format!(r"{ext}\OpenWithProgids"))));
        }
        assert!(!on
            .iter()
            .any(|c| c[1].ends_with(".zip") || c[1].ends_with(".mp4")));
        assert_eq!(windows::cdg_default()[1], r"HKCU\Software\Classes\.cdg");
        let off = windows::off_commands();
        assert_eq!(off.len(), on.len() - 3, "the app's key, and each Open with");
        // Reading `reg query`'s answer.
        let q = "\r\nHKEY_CURRENT_USER\\Software\\Classes\\.cdg\r\n    (Default)    REG_SZ    AbyssalCDG.Song\r\n\r\n";
        assert_eq!(windows::default_in(q).as_deref(), Some("AbyssalCDG.Song"));
        let empty =
            "\r\nHKEY_CURRENT_USER\\Software\\Classes\\.cdg\r\n    (Default)    REG_SZ    \r\n";
        assert_eq!(windows::default_in(empty), None);
        assert_eq!(windows::default_in(""), None);
    }

    #[test]
    fn linux_quotes_the_program_and_lists_the_types() {
        let e = linux::desktop_entry(Path::new("/home/me/Apps/Abyssal $1 \"x\" 100%.AppImage"));
        assert!(
            e.contains(r#"Exec="/home/me/Apps/Abyssal \$1 \"x\" 100%%.AppImage" %F"#),
            "{e}"
        );
        assert!(e.contains("MimeType=application/x-cdg;application/zip;video/mp4;"));
        assert!(e.contains("NoDisplay=true"));
        assert!(linux::mime_xml().contains("<glob pattern=\"*.cdg\""));
    }

    #[test]
    fn linux_makes_abyssal_the_cdg_app_in_the_list() {
        assert_eq!(
            linux::with_us(""),
            "[Default Applications]\napplication/x-cdg=abyssal-cdg-open.desktop;\n"
        );
        // Someone else's .cdg app is replaced (they said yes); the rest stays.
        let list = "[Added Associations]\nx/y=a.desktop\n[Default Applications]\n\
                    application/x-cdg=other.desktop\ntext/plain=gedit.desktop\n";
        assert_eq!(
            linux::with_us(list),
            "[Added Associations]\nx/y=a.desktop\n[Default Applications]\n\
             text/plain=gedit.desktop\napplication/x-cdg=abyssal-cdg-open.desktop;\n"
        );
        assert_eq!(linux::with_us(&linux::with_us(list)), linux::with_us(list));
    }

    #[test]
    fn stopping_on_linux_takes_only_abyssal_out_of_the_list() {
        let list = "[Default Applications]\napplication/x-cdg=abyssal-cdg-open.desktop\n\
                    application/zip=org.gnome.FileRoller.desktop;abyssal-cdg-open.desktop;\n\
                    text/plain=gedit.desktop\n[Added Associations]\n";
        assert_eq!(
            linux::without_us(list),
            "[Default Applications]\napplication/zip=org.gnome.FileRoller.desktop;\n\
             text/plain=gedit.desktop\n[Added Associations]\n"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_on_then_off_leaves_nothing() {
        // Temporary folders only: never this computer's real settings.
        let d = crate::host::library::tests::TempDir::new("file-types");
        let (data, config) = (d.0.join("data"), d.0.join("config"));
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(
            config.join("mimeapps.list"),
            "[Default Applications]\ntext/plain=gedit.desktop\n",
        )
        .unwrap();
        let exe = Path::new("/opt/abyssal/abyssal-cdg");
        linux::apply(&data, &config, exe, true).unwrap();
        assert!(linux::is_on(&data));
        assert!(data.join("mime/packages").join(linux::MIME_FILE).is_file());
        let list = std::fs::read_to_string(config.join("mimeapps.list")).unwrap();
        assert!(
            list.contains("application/x-cdg=abyssal-cdg-open.desktop;"),
            "{list}"
        );
        linux::apply(&data, &config, exe, false).unwrap();
        assert!(!linux::is_on(&data));
        assert!(!data.join("mime/packages").join(linux::MIME_FILE).exists());
        assert_eq!(
            std::fs::read_to_string(config.join("mimeapps.list")).unwrap(),
            "[Default Applications]\ntext/plain=gedit.desktop\n"
        );
    }
}
