//! Files on disk: each is replaced whole.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use crate::Problem;

fn unwritable(path: &Path, why: &io::Error) -> Problem {
    let fix = match why.kind() {
        ErrorKind::PermissionDenied => "Close what has it open, or give this user leave to write",
        ErrorKind::StorageFull => "Make room on the disk",
        _ => "Check that its folder is there and can be written to",
    };
    Problem::new(path, None, format!("it cannot be written: {why}"), fix)
}

/// Puts the bytes in the place of what is there. They are written beside it and renamed
/// over it, so that a crash leaves the old file or the new one.
pub(crate) fn replace(path: &Path, bytes: &[u8]) -> Result<(), Problem> {
    let failed = |why: io::Error| unwritable(path, &why);
    // A link stays one: what it leads to is replaced.
    let old = fs::canonicalize(path).ok();
    let to = old.as_deref().unwrap_or(path);
    let folder = to.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder).map_err(failed)?;
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    // An ending no reader of project folders knows.
    let beside = folder.join(format!(".{name}.{}.writing", std::process::id()));
    let write = || -> io::Result<()> {
        let mut file = File::create(&beside)?;
        file.write_all(bytes)?;
        if old.is_some() {
            // Where there is something to lose, the new one is on the disk first.
            file.sync_all()?;
            drop(file);
            fs::set_permissions(&beside, fs::metadata(to)?.permissions())?;
        }
        fs::rename(&beside, to)
    };
    write().map_err(|why| {
        let _ = fs::remove_file(&beside);
        failed(why)
    })
}

pub(crate) fn remove(path: &Path) -> Result<(), Problem> {
    fs::remove_file(path).map_err(|why| unwritable(path, &why))
}

/// What is in a file, or none where there is no file.
pub(crate) fn read(path: &Path) -> Result<Option<Vec<u8>>, Problem> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(why) if why.kind() == ErrorKind::NotFound => Ok(None),
        Err(why) => Err(unreadable(path, &why)),
    }
}

fn unreadable(path: &Path, why: &io::Error) -> Problem {
    let fix = "Check that it can be opened";
    Problem::new(path, None, format!("it cannot be read: {why}"), fix)
}

/// Whether there is a folder with anything in it, or a file.
pub(crate) fn has_any(folder: &Path) -> Result<bool, Problem> {
    match fs::read_dir(folder) {
        Ok(mut entries) => Ok(entries.next().is_some()),
        Err(why) if why.kind() == ErrorKind::NotFound => Ok(false),
        Err(why) => Err(unreadable(folder, &why)),
    }
}

/// Adds every file in a folder and the folders in it, in order.
pub(crate) fn files_in(folder: &Path, files: &mut Vec<PathBuf>) -> Result<(), Problem> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(why) if why.kind() == ErrorKind::NotFound => return Ok(()),
        Err(why) => return Err(unreadable(folder, &why)),
    };
    let entries: io::Result<Vec<_>> = entries.collect();
    let mut entries = entries.map_err(|why| unreadable(folder, &why))?;
    entries.sort_unstable_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let kind = entry.file_type();
        if kind.map_err(|why| unreadable(folder, &why))?.is_dir() {
            files_in(&entry.path(), files)?;
        } else {
            files.push(entry.path());
        }
    }
    Ok(())
}
