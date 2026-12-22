//! Writing files so that a crash leaves the old content or the new one, never a half.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

const RENAME_ATTEMPTS: usize = 10;
const RENAME_PAUSE: Duration = Duration::from_millis(50);
const ERROR_SHARING_VIOLATION: i32 = 32;

/// The file that becomes `path` once it is written whole.
fn draft_of(path: &Path) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(".tmp");

    name.into()
}

/// Whether a rename may have failed because another program has one of the files open.
fn is_in_use(error: &io::Error) -> bool {
    // The standard library has a kind for a target that is open, but not for a source.
    let is_source_open = cfg!(windows) && error.raw_os_error() == Some(ERROR_SHARING_VIOLATION);

    is_source_open || error.kind() == io::ErrorKind::PermissionDenied
}

/// Backup programs and virus scanners open files for a moment, and Windows does not rename or replace them then.
/// `pause` lets that moment pass.
fn rename_patiently(from: &Path, to: &Path, mut pause: impl FnMut()) -> io::Result<()> {
    for _ in 1..RENAME_ATTEMPTS {
        match fs::rename(from, to) {
            Err(error) if is_in_use(&error) => pause(),
            outcome => return outcome,
        }
    }

    fs::rename(from, to)
}

/// Write `contents` to `path`. Folders on the way to it are made.
pub(super) fn replace(path: &Path, contents: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }

    let draft = draft_of(path);
    let mut file = File::create(&draft)?;
    file.write_all(contents)?;

    // A power cut could otherwise leave the new name on a file that is still empty.
    file.sync_all()?;

    // Windows does not rename a file that is open.
    drop(file);

    rename_patiently(&draft, path, || thread::sleep(RENAME_PAUSE))
}

/// Remove what an interrupted [`replace`] of `path` left.
pub(super) fn remove_draft(path: &Path) -> io::Result<()> {
    match fs::remove_file(draft_of(path)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        Ok(()) | Err(_) => Ok(()),
    }
}

/// Run `job`, which waits for the disk, away from the threads of the async runtime. It ends even if nobody waits.
pub(super) async fn off_thread<T, F>(job: F) -> io::Result<T>
where
    T: Send + 'static,
    F: FnOnce() -> io::Result<T> + Send + 'static,
{
    tokio::task::spawn_blocking(job).await?
}

#[cfg(all(test, windows))]
mod tests {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;
    use crate::test_folder::TestFolder;

    const SHARE_READ: u32 = 1;

    #[test]
    fn a_file_that_is_open_for_a_moment_is_replaced_after_that() {
        let folder = TestFolder::new("open-file");
        let (path, draft) = (folder.path().join("plugins.json"), folder.path().join("plugins.json.tmp"));
        fs::write(&path, "old").unwrap();
        fs::write(&draft, "new").unwrap();
        let mut reader = OpenOptions::new().read(true).share_mode(SHARE_READ).open(&path).map(Some).unwrap();

        rename_patiently(&draft, &path, || drop(reader.take())).unwrap();

        assert!(reader.is_none(), "the open file was no obstacle");
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
    }
}
