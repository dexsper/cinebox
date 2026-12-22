//! `plugins.lock`: keeps two registries out of one folder.

use std::fs::{File, TryLockError};
use std::io;
use std::path::Path;
use std::time::Duration;

use super::{RegistryError, disk};

const LOCK_FILE: &str = "plugins.lock";

/// A window that was just closed needs a moment to stop its plugins.
const ATTEMPTS: usize = 30;
const PAUSE: Duration = Duration::from_millis(100);

/// The folder belongs to one registry while this exists. The system takes the lock back when the app goes down.
#[derive(Debug)]
pub(super) struct FolderLock {
    // Only owned. `None` where the system or the file system has no locks.
    _file: Option<File>,
}

impl FolderLock {
    /// # Errors
    ///
    /// [`RegistryError::InUse`] when somebody else has the folder and does not leave it within a few seconds.
    pub(super) async fn take(folder: &Path) -> Result<Self, RegistryError> {
        for _ in 1..ATTEMPTS {
            match Self::try_take(folder).await {
                Err(RegistryError::InUse(_)) => tokio::time::sleep(PAUSE).await,
                outcome => return outcome,
            }
        }

        Self::try_take(folder).await
    }

    async fn try_take(folder: &Path) -> Result<Self, RegistryError> {
        let path = folder.join(LOCK_FILE);
        let unusable = |source| RegistryError::Folder { path: folder.to_owned(), source };

        let locked = disk::off_thread(move || {
            let file = File::options().create(true).write(true).truncate(false).open(path)?;
            let outcome = file.try_lock();

            Ok((file, outcome))
        });

        let (file, outcome) = locked.await.map_err(unusable)?;

        match outcome {
            Ok(()) => Ok(Self { _file: Some(file) }),
            Err(TryLockError::WouldBlock) => Err(RegistryError::InUse(folder.to_owned())),
            Err(TryLockError::Error(error)) if error.kind() == io::ErrorKind::Unsupported => Ok(Self { _file: None }),
            Err(TryLockError::Error(source)) => Err(unusable(source)),
        }
    }
}
