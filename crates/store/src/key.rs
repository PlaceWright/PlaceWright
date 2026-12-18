//! A native client's guest key, kept in a file in the game's save folder.
//!
//! The file holds the key's 32-byte seed as 64 hexadecimal digits and a line end.
//! Its protection is the folder's: the user's own application data, which on Windows
//! only that user and the machine's administrators can read, and on Unix the file is
//! made readable by its owner alone (mode 600). It is not encrypted: anything that
//! can read the user's files, as the user or an administrator, or a backup of them,
//! can copy the key and log in as that guest.

use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use placewright_login::{GuestKey, KeyStore, SEED_LEN};

/// The file name of the guest key in a save folder.
pub const KEY_FILE_NAME: &str = "guest.key";

/// A guest key's seed in one file.
#[derive(Clone, Debug)]
pub struct GuestKeyFile {
    path: PathBuf,
}

impl GuestKeyFile {
    pub fn new(path: impl Into<PathBuf>) -> GuestKeyFile {
        GuestKeyFile { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn unreadable(&self, why: &str) -> String {
        format!(
            "the guest key in `{}` cannot be read ({why}). It was left as it is, since it \
             stands for a user; move it away to play as a new one",
            self.path.display()
        )
    }
}

fn hex(seed: &[u8; SEED_LEN]) -> String {
    seed.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<[u8; SEED_LEN]> {
    let text = text.strip_suffix('\n').unwrap_or(text);
    let text = text.strip_suffix('\r').unwrap_or(text);
    if text.len() != SEED_LEN * 2 || !text.is_ascii() {
        return None;
    }
    let mut seed = [0; SEED_LEN];
    for (index, byte) in seed.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(seed)
}

impl KeyStore for GuestKeyFile {
    fn load(&mut self) -> Result<Option<[u8; SEED_LEN]>, String> {
        match std::fs::read(&self.path) {
            Ok(bytes) => {
                let text = std::str::from_utf8(&bytes).map_err(|_| self.unreadable("not text"))?;
                unhex(text)
                    .map(Some)
                    .ok_or_else(|| self.unreadable("not 64 hexadecimal digits"))
            }
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(self.unreadable(&error.to_string())),
        }
    }

    fn keep(&mut self, seed: [u8; SEED_LEN]) -> Result<[u8; SEED_LEN], String> {
        let mut options = OpenOptions::new();
        // Never over another run's key: that one may already stand for a user.
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let cannot = |error: std::io::Error| {
            format!(
                "cannot keep the guest key in `{}`: {error}",
                self.path.display()
            )
        };
        let mut file = match options.open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                return self
                    .load()?
                    .ok_or_else(|| self.unreadable("it vanished as it was made"));
            }
            Err(error) => return Err(cannot(error)),
        };
        file.write_all(format!("{}\n", hex(&seed)).as_bytes())
            .and_then(|()| file.sync_all())
            .map_err(cannot)?;
        Ok(seed)
    }
}

/// The guest key kept in a save folder, made from the operating system's randomness
/// and kept there the first time. Makes the folder if it is not there.
pub fn guest_key(folder: impl AsRef<Path>) -> Result<GuestKey, String> {
    let folder = folder.as_ref();
    std::fs::create_dir_all(folder)
        .map_err(|error| format!("cannot make `{}`: {error}", folder.display()))?;
    let mut file = GuestKeyFile::new(folder.join(KEY_FILE_NAME));
    GuestKey::load_or_make(&mut file, || {
        let mut seed = [0; SEED_LEN];
        getrandom::fill(&mut seed).map_err(|error| format!("cannot make a guest key: {error}"))?;
        Ok(seed)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_reads_back_and_bad_text_does_not() {
        let seed: [u8; SEED_LEN] = std::array::from_fn(|i| (i * 9) as u8);
        assert_eq!(unhex(&format!("{}\n", hex(&seed))), Some(seed));
        assert_eq!(unhex(&format!("{}\r\n", hex(&seed))), Some(seed));
        assert_eq!(unhex(&hex(&seed)[1..]), None);
        assert_eq!(unhex(&"zz".repeat(SEED_LEN)), None);
        assert_eq!(unhex(&"é".repeat(SEED_LEN)), None);
    }
}
