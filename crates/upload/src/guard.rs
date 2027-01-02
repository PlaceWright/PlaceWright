//! One upload at a time for a project on a computer: two would each send what the other is
//! sending.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

/// The project's folder of things for this computer alone.
const FOLDER: &str = ".placewright";

/// Held for as long as an upload runs. The system lets go of it however the program ends.
pub(crate) struct Guard {
    _file: File,
}

impl Guard {
    /// Takes the project's uploads for this program, given its `assets.lock.toml`.
    pub(crate) fn take(lock: &Path) -> Result<Guard, String> {
        let folder = lock.with_file_name(FOLDER);
        let path: PathBuf = folder.join("uploading");
        let failed = |error: std::io::Error| format!("cannot write {}: {error}", path.display());
        std::fs::create_dir_all(&folder).map_err(failed)?;
        // So that git leaves the folder alone, whatever the project's own ignore file says.
        let ignore = folder.join(".gitignore");
        if !ignore.exists() {
            std::fs::write(&ignore, "*\n").map_err(failed)?;
        }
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
