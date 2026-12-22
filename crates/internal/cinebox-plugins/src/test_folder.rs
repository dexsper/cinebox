//! Folders for tests that need real files.

use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{env, fs, process, thread};

const REMOVAL_ATTEMPTS: usize = 400;
const REMOVAL_PAUSE: Duration = Duration::from_millis(25);

/// A folder of one test, removed with everything in it. Whoever keeps files open there has to be dropped before.
pub(crate) struct TestFolder(PathBuf);

impl TestFolder {
    /// `test` has to differ from the names in the other tests.
    pub(crate) fn new(test: &str) -> Self {
        let path = env::temp_dir().join(format!("cinebox-plugins-{test}-{}", process::id()));
        fs::create_dir(&path).unwrap();

        Self(path)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestFolder {
    fn drop(&mut self) {
        // SQLite closes its files on a thread of its own, a moment after its owner is gone.
        for _ in 0..REMOVAL_ATTEMPTS {
            if fs::remove_dir_all(&self.0).is_ok() {
                return;
            }

            thread::sleep(REMOVAL_PAUSE);
        }

        // A second panic would abort the process and take the results of the other tests with it.
        assert!(thread::panicking(), "{} is still in use", self.0.display());
    }
}
