//! One upload at a time for a project on a computer: two would each send what the other is
//! sending.

use std::fs::{File, TryLockError};
use std::path::Path;

use placewright_native::files;

/// Held for as long as an upload runs. The system lets go of it however the program ends.
pub(crate) struct Guard {
    _file: File,
}

impl Guard {
    /// Takes the project's uploads for this program, given its `assets.lock.toml`.
    pub(crate) fn take(lock: &Path) -> Result<Guard, String> {
        let project = lock.parent().unwrap_or(Path::new(""));
        let path = files::own_folder(project)?.join("uploading");
        let failed = |error: std::io::Error| format!("cannot write {}: {error}", path.display());
        let file = File::create(&path).map_err(failed)?;
        match file.try_lock() {
            Ok(()) => Ok(Guard { _file: file }),
            Err(TryLockError::WouldBlock) => {
                Err("another upload of this project is running. Wait for it to end".to_owned())
            }
            Err(TryLockError::Error(error)) => Err(failed(error)),
        }
    }
}
