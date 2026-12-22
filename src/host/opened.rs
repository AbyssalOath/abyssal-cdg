//! Files the system asks the app to open while it's running: a karaoke
//! song double-clicked with Abyssal already open.
//!
//! - **Windows and Linux** start the program again, with the file on its
//!   command line. That second copy hands the file to the first one and
//!   quits, so the song plays in the window that's already open (and two
//!   copies never play at once). The first copy holds a lock file
//!   (`instance.lock`) and listens on a port of this computer only
//!   (`127.0.0.1`), written with a random password in `instance.json`,
//!   readable only by this user. Starting the app with no file still
//!   opens a new window, as before.
//! - **A Mac** tells the running app instead, through its app delegate's
//!   `application:openURLs:` (also for the file it was started with).
//!   winit has its own delegate, so the method is added to it just before
//!   the app finishes launching (see `mac`).
//!
//! Either way, the files land in one queue that the app empties every
//! frame ([`take`]).

use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

static QUEUE: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static CTX: OnceLock<egui::Context> = OnceLock::new();

const LOCK: &str = "instance.lock";
const INFO: &str = "instance.json";
/// The most a hand-off may be: a few thousand paths.
const MAX_MESSAGE: u64 = 1 << 20;

/// Files to open, in the order they came.
pub fn push(paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    QUEUE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .extend(paths);
    if let Some(ctx) = CTX.get() {
        ctx.request_repaint();
        // Bring the window forward: the song plays in it.
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }
}

/// The files that came since the last call.
pub fn take() -> Vec<PathBuf> {
    std::mem::take(&mut *QUEUE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// So files that come later wake the app. Call once, when it starts.
pub fn set_context(ctx: &egui::Context) {
    let _ = CTX.set(ctx.clone());
}

#[derive(Serialize, Deserialize)]
struct Info {
    port: u16,
    token: String,
}

#[derive(Serialize, Deserialize)]
struct HandOff {
    token: String,
    paths: Vec<PathBuf>,
}

/// What [`start`] found.
pub enum Start {
    /// Another copy of the app took the files: quit now.
    HandedOver,
    /// This is the app. Keep the value alive while it runs.
    Run(Option<Instance>),
}

/// The running app's lock and listener.
pub struct Instance {
    _lock: std::fs::File,
}

/// Same strings, in a time that doesn't depend on where they differ.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// Called first thing. With files to open and another copy already
/// running, hands them to it. Otherwise this copy becomes the one that
/// others hand files to.
pub fn start(dir: Option<&Path>, paths: &[PathBuf]) -> Start {
    let Some(dir) = dir else {
        return Start::Run(None);
    };
    let _ = std::fs::create_dir_all(dir);
    let Ok(lock) = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(LOCK))
    else {
        return Start::Run(None);
    };
    if lock.try_lock().is_ok() {
        return Start::Run(listen(dir, lock));
    }
    // Another copy is running (or just starting: several files opened at
    // once start several copies together). Give it a moment to listen.
    if !paths.is_empty() {
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until {
            if hand_over(dir, paths).is_ok() {
                return Start::HandedOver;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    Start::Run(None)
}

fn hand_over(dir: &Path, paths: &[PathBuf]) -> std::io::Result<()> {
    let info: Info = serde_json::from_slice(&std::fs::read(dir.join(INFO))?)?;
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], info.port));
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_millis(500))?;
    s.set_read_timeout(Some(Duration::from_secs(2)))?;
    // The other copy may run in another folder: send whole paths.
    let paths = paths
        .iter()
        .map(|p| std::path::absolute(p).unwrap_or_else(|_| p.clone()))
        .collect();
    let mut msg = serde_json::to_vec(&HandOff {
        token: info.token,
        paths,
    })?;
    msg.push(b'\n');
    s.write_all(&msg)?;
    let mut reply = String::new();
    BufReader::new(s).read_line(&mut reply)?;
    if reply.trim() == "ok" {
        Ok(())
    } else {
        Err(std::io::Error::other("refused"))
    }
}

fn new_token() -> Option<String> {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).ok()?;
    Some(b.iter().map(|x| format!("{x:02x}")).collect())
}

fn listen(dir: &Path, lock: std::fs::File) -> Option<Instance> {
    let token = new_token()?;
    let listener = TcpListener::bind(("127.0.0.1", 0)).ok()?;
    let port = listener.local_addr().ok()?.port();
    let json = serde_json::to_vec(&Info {
        port,
        token: token.clone(),
    })
    .ok()?;
    write_private(&dir.join(INFO), &json).ok()?;
    std::thread::Builder::new()
        .name("open-files".into())
        .spawn(move || {
            for conn in listener.incoming().flatten() {
                let _ = serve(conn, &token);
            }
        })
        .ok()?;
    Some(Instance { _lock: lock })
}

fn serve(conn: TcpStream, token: &str) -> std::io::Result<()> {
    conn.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut line = Vec::new();
    BufReader::new((&conn).take(MAX_MESSAGE)).read_until(b'\n', &mut line)?;
    let msg: HandOff = serde_json::from_slice(&line)?;
    let mut conn = conn;
    if !same(&msg.token, token) {
        conn.write_all(b"no\n")?;
        return Ok(());
    }
    conn.write_all(b"ok\n")?;
    push(msg.paths);
    Ok(())
}

/// Writes a file only this user can read (the password is in it).
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut o = std::fs::OpenOptions::new();
    o.create(true).truncate(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    f.write_all(bytes)
}

/// On a Mac: hears about files opened from the Finder. Call before the app
/// starts launching (eframe's `event_loop_builder`).
#[cfg(target_os = "macos")]
pub mod mac {
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::{class, msg_send, sel};
    use std::ffi::{c_char, CStr};
    use std::path::PathBuf;

    /// `application:openURLs:`, added to winit's app delegate.
    unsafe extern "C-unwind" fn open_urls(
        _this: *mut AnyObject,
        _cmd: Sel,
        _app: *mut AnyObject,
        urls: *mut AnyObject,
    ) {
        if urls.is_null() {
            return;
        }
        let mut paths = Vec::new();
        let n: usize = msg_send![urls, count];
        for i in 0..n {
            let url: *mut AnyObject = msg_send![urls, objectAtIndex: i];
            if url.is_null() {
                continue;
            }
            let path: *mut AnyObject = msg_send![url, path];
            if path.is_null() {
                continue;
            }
            let c: *const c_char = msg_send![path, UTF8String];
            if !c.is_null() {
                paths.push(PathBuf::from(
                    CStr::from_ptr(c).to_string_lossy().into_owned(),
                ));
            }
        }
        super::push(paths);
    }

    fn add_method() {
        let Some(cls) = AnyClass::get(c"WinitApplicationDelegate") else {
            return;
        };
        unsafe {
            let imp: Imp = std::mem::transmute::<
                unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject),
                Imp,
            >(open_urls);
            objc2::ffi::class_addMethod(
                cls as *const AnyClass as *mut AnyClass,
                sel!(application:openURLs:),
                imp,
                c"v@:@@".as_ptr(),
            );
            // AppKit notes what the delegate can do when it's set: set it
            // again, so it sees the new method.
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let delegate: *mut AnyObject = msg_send![app, delegate];
            if !delegate.is_null() {
                let _: () = msg_send![app, setDelegate: delegate];
            }
        }
    }

    /// Adds the method when the app is about to finish launching: winit's
    /// delegate exists by then, and the files it was opened with come
    /// right after.
    pub fn install() {
        objc2::rc::autoreleasepool(|_| unsafe {
            let center: *mut AnyObject = msg_send![class!(NSNotificationCenter), defaultCenter];
            let name: *mut AnyObject = msg_send![
                class!(NSString),
                stringWithUTF8String: c"NSApplicationWillFinishLaunchingNotification".as_ptr()
            ];
            let block = block2::RcBlock::new(|_note: *mut AnyObject| add_method());
            let none: *mut AnyObject = std::ptr::null_mut();
            let _observer: *mut AnyObject = msg_send![
                center,
                addObserverForName: name,
                object: none,
                queue: none,
                usingBlock: &*block
            ];
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::library::tests::TempDir;

    #[test]
    fn a_second_copy_hands_its_files_to_the_first() {
        let d = TempDir::new("instance");
        let first = start(Some(&d.0), &[]);
        assert!(matches!(first, Start::Run(Some(_))));
        let info = std::fs::read_to_string(d.0.join(INFO)).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(d.0.join(INFO))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0, "only this user can read the password");
        }
        // A copy with nothing to open just runs (a second window).
        assert!(matches!(start(Some(&d.0), &[]), Start::Run(None)));
        let song = PathBuf::from("/songs/Toto - Africa.zip");
        assert!(matches!(
            start(Some(&d.0), std::slice::from_ref(&song)),
            Start::HandedOver
        ));
        let until = Instant::now() + Duration::from_secs(2);
        let mut got = Vec::new();
        while got.is_empty() && Instant::now() < until {
            got = take();
            std::thread::sleep(Duration::from_millis(20));
        }
        // Made a full path first (on Windows, given its drive letter).
        assert_eq!(got, [std::path::absolute(&song).unwrap()]);
        // The wrong password is refused, and nothing is queued.
        let mut info: Info = serde_json::from_str(&info).unwrap();
        info.token = "0".repeat(64);
        std::fs::write(d.0.join(INFO), serde_json::to_vec(&info).unwrap()).unwrap();
        assert!(hand_over(&d.0, &[PathBuf::from("/x.zip")]).is_err());
        std::thread::sleep(Duration::from_millis(100));
        assert!(take().is_empty());
        drop(first);
    }

    #[test]
    fn passwords_compare_whole() {
        assert!(same("abc", "abc"));
        assert!(!same("abc", "abd"));
        assert!(!same("abc", "ab"));
    }
}
