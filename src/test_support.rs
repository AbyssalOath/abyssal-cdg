//! Helpers shared by tests.

/// An app id for a test of something saved in the app's data folder
/// (`eframe::storage_dir`), with its own folder so a test never touches a
/// real run's files. The folder is deleted when this is dropped - at the end
/// of the test, even a failing one - so test runs don't leave folders
/// behind in the user's data directory.
pub struct TestAppId(pub String);

impl TestAppId {
    pub fn new(prefix: &str, label: &str) -> Self {
        TestAppId(format!(
            "abyssal-cdg-{prefix}-test-{label}-{}",
            std::process::id()
        ))
    }
}

impl std::ops::Deref for TestAppId {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl Drop for TestAppId {
    fn drop(&mut self) {
        if let Some(dir) = eframe::storage_dir(&self.0) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Held by every test that opens the sound output, so no two do at once
/// (the app never starts two players on separate threads). `None` means
/// skip the test: on Windows CI machines, which have no speakers, opening
/// the sound output crashes the whole test program (inside Windows' audio
/// system, not this app's code - the same output code has played sound on
/// real Windows computers since 0.2). macOS CI and Linux still run them.
#[cfg_attr(not(feature = "host"), allow(dead_code))]
pub fn sound_output_lock() -> Option<std::sync::MutexGuard<'static, ()>> {
    if cfg!(windows) && std::env::var_os("CI").is_some() {
        eprintln!("opens the sound output: skipped on Windows CI");
        return None;
    }
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    Some(LOCK.lock().unwrap_or_else(|e| e.into_inner()))
}
