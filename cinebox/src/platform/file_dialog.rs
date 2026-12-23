//! The file dialog of a desktop. It has a window and a thread of its own, so the app goes on under it.

use std::convert::Infallible;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use egui_async::Bind;
use rfd::AsyncFileDialog;

use super::{FilePick, FileRequest};

#[derive(Debug)]
pub(crate) struct FileDialog {
    pick: Mutex<Bind<FilePick, Infallible>>,
}

impl Default for FileDialog {
    fn default() -> Self {
        Self { pick: Mutex::new(Bind::new(true)) }
    }
}

impl FileDialog {
    pub(crate) fn open(&self, request: &FileRequest) {
        let mut pick = self.pick();
        if pick.is_pending() {
            return;
        }

        let dialog = AsyncFileDialog::new().add_filter(request.name.as_str(), request.extensions);
        let max_bytes = request.max_bytes;

        pick.request(async move {
            let Some(file) = dialog.pick_file().await else { return Ok(FilePick::Cancelled) };

            Ok(read_picked(file.path().to_owned(), max_bytes).await)
        });
    }

    /// How the dialog ended, once.
    pub(crate) fn take(&self) -> Option<FilePick> {
        self.pick().take_ok()
    }

    fn pick(&self) -> MutexGuard<'_, Bind<FilePick, Infallible>> {
        // A panic under the lock leaves a dialog that is open or not, and both are whole.
        self.pick.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

async fn read_picked(path: PathBuf, max_bytes: usize) -> FilePick {
    let read = tokio::task::spawn_blocking(move || read_file(&path, max_bytes)).await;

    match read {
        Ok(Ok(pick)) => pick,
        Ok(Err(error)) => FilePick::Failed(error.to_string()),
        Err(error) => FilePick::Failed(error.to_string()),
    }
}

fn read_file(path: &Path, max_bytes: usize) -> io::Result<FilePick> {
    let mut contents = Vec::new();
    let limit = u64::try_from(max_bytes).unwrap_or(u64::MAX);

    // One byte more tells a file of exactly the allowed size from a larger one.
    File::open(path)?.take(limit.saturating_add(1)).read_to_end(&mut contents)?;

    if contents.len() > max_bytes {
        return Ok(FilePick::TooBig);
    }

    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();

    Ok(FilePick::Picked { name, contents })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_file_up_to_the_limit() -> io::Result<()> {
        let path = std::env::temp_dir().join(format!("cinebox-file-dialog-{}.ts", std::process::id()));
        std::fs::write(&path, "12345")?;

        let allowed = read_file(&path, 5)?;
        let refused = read_file(&path, 4)?;
        std::fs::remove_file(&path)?;

        let FilePick::Picked { name, contents } = allowed else { panic!("the file is not too big") };
        assert_eq!(path.file_name().unwrap().to_string_lossy(), name);
        assert_eq!(contents, b"12345");
        assert_eq!(refused, FilePick::TooBig);

        Ok(())
    }
}
