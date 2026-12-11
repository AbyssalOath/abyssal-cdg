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
