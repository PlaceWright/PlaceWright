//! Folders made, and secrets kept in files of their own.

use std::fs::OpenOptions;
use std::io::{self, ErrorKind, Write};
use std::path::Path;

/// Makes a folder and those above it, if they are not there.
pub fn make_folder(folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder)
        .map_err(|error| format!("cannot make `{}`: {error}", folder.display()))
}

/// Writes a new file, readable by its owner alone on Unix, and waits for it to be on
/// the disk. A file that is there already is left alone, and is the error
/// [`ErrorKind::AlreadyExists`].
pub fn write_secret(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Keeps a secret made now, as [`write_secret`] does. `false` if another program kept
/// one there first: the caller reads that one and forgets its own, so that two starts
/// at once cannot each go on with a different secret.
pub fn keep_secret(path: &Path, bytes: &[u8]) -> io::Result<bool> {
    match write_secret(path, bytes) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_secret_kept_stays_and_is_the_owners_alone() {
        let folder =
            std::env::temp_dir().join(format!("placewright-keep-secret-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let path = folder.join("deep/secret");
        assert!(keep_secret(&path, b"no folder").is_err());
        make_folder(&folder.join("deep")).unwrap();
        assert!(keep_secret(&path, b"first").unwrap());
        assert!(!keep_secret(&path, b"second").unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), b"first");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
