//! Files read and written and folders made, with each failure in words that name the
//! file, and secrets kept in files of their own.

use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, ErrorKind, Write};
use std::path::{Path, PathBuf};

/// Makes a folder and those above it, if they are not there.
pub fn make_folder(folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder)
        .map_err(|error| format!("cannot make `{}`: {error}", folder.display()))
}

/// The folder of a project's that holds what is this computer's own.
pub const OWN_FOLDER: &str = ".placewright";

/// Makes [`OWN_FOLDER`] in a project's folder, if it is not there, with an ignore file that
/// has git leave all of it alone, whatever the project's own says: a secret may be in it.
pub fn own_folder(project: &Path) -> Result<PathBuf, String> {
    let folder = project.join(OWN_FOLDER);
    make_folder(&folder)?;
    let ignore = folder.join(".gitignore");
    if !ignore.exists() {
        write(&ignore, b"*\n")?;
    }
    Ok(folder)
}

/// Writes a file whole, in a folder that is there.
pub fn write(path: impl AsRef<Path>, bytes: &[u8]) -> Result<(), String> {
    let path = path.as_ref();
    std::fs::write(path, bytes).map_err(|error| cannot_write(path, &error))
}

/// Writes a file a piece at a time, in a folder that is there, for one too large to be
/// made in memory first.
pub fn write_with(
    path: impl AsRef<Path>,
    fill: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> Result<(), String> {
    let path = path.as_ref();
    let filled = File::create(path).and_then(|file| {
        let mut out = BufWriter::new(file);
        fill(&mut out)?;
        out.flush()
    });
    filled.map_err(|error| cannot_write(path, &error))
}

/// Reads a file whole.
pub fn read(path: impl AsRef<Path>) -> Result<Vec<u8>, String> {
    let path = path.as_ref();
    std::fs::read(path).map_err(|error| cannot_read(path, &error))
}

/// Reads a text file whole.
pub fn read_text(path: impl AsRef<Path>) -> Result<String, String> {
    let path = path.as_ref();
    std::fs::read_to_string(path).map_err(|error| cannot_read(path, &error))
}

/// That a file or a folder cannot be read, and why.
pub fn cannot_read(path: &Path, error: &dyn std::fmt::Display) -> String {
    format!("cannot read `{}`: {error}", path.display())
}

/// That a file cannot be written, and why.
pub fn cannot_write(path: &Path, error: &dyn std::fmt::Display) -> String {
    format!("cannot write `{}`: {error}", path.display())
}

/// The files of a folder that are named for a number, as `123.png`, by that number: how
/// the assets of a place are kept beside it. A folder that is not there holds none.
pub fn numbered(folder: &Path) -> Vec<(u64, PathBuf)> {
    let Ok(read) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<(u64, PathBuf)> = read
        .flatten()
        .map(|item| item.path())
        .filter(|path| path.is_file())
        .filter_map(|path| Some((path.file_stem()?.to_str()?.parse().ok()?, path)))
        .collect();
    files.sort();
    files
}

/// The files of a folder and of those in it, each by its path from there with `/` between
/// its parts. A folder that is not there holds none.
pub fn under(folder: &Path) -> Vec<(String, PathBuf)> {
    let mut files = Vec::new();
    for path in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = path.file_name().to_string_lossy().into_owned();
        let path = path.path();
        if path.is_dir() {
            let inner = under(&path).into_iter();
            files.extend(inner.map(|(inner, path)| (format!("{name}/{inner}"), path)));
        } else {
            files.push((name, path));
        }
    }
    files.sort();
    files
}

/// Makes a folder that this user alone may look into, which was not there.
pub fn private_folder(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    std::fs::create_dir(path)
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
    fn a_projects_own_folder_is_kept_from_git_whoever_made_it() {
        let name = format!("placewright-own-folder-{}", std::process::id());
        let project = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&project);
        // One that was there without an ignore file gets one.
        make_folder(&project.join(OWN_FOLDER)).unwrap();
        let folder = own_folder(&project).unwrap();
        let ignore = folder.join(".gitignore");
        assert_eq!(std::fs::read(&ignore).unwrap(), b"*\n");
        // What somebody wrote there is theirs.
        write(&ignore, b"*\n!notes\n").unwrap();
        assert_eq!(own_folder(&project).unwrap(), folder);
        assert_eq!(std::fs::read(&ignore).unwrap(), b"*\n!notes\n");
        std::fs::remove_dir_all(&project).unwrap();
    }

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
