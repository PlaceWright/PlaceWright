//! A native client's guest key, kept in a file in the game's save folder.
//!
//! The file is two lines: a first line naming the form and how the seed is protected,
//! `placewright guest key 1 dpapi-user` or `placewright guest key 1 plain`, then the
//! payload in hexadecimal digits. On Windows the payload is the 32-byte seed wrapped
//! with the system's data protection (DPAPI) for the Windows account that made it, so
//! a copy of the file is no use on another machine or to another account. Elsewhere it
//! is the seed itself, in a file only its owner may read (mode 600). Neither stops
//! software running as the same user, which can read or unwrap the key as the game does.
//!
//! A file in the first form, the seed alone as 64 hexadecimal digits, is still read,
//! and is rewritten in the form this platform writes the first time it is loaded.

use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use placewright_login::{GuestKey, KeyStore, SEED_LEN};

/// The file name of the guest key in a save folder.
pub const KEY_FILE_NAME: &str = "guest.key";

/// The start of a key file's first line: the form and its version.
const HEADER: &str = "placewright guest key 1";

/// How a kept seed is protected.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Protection {
    /// The seed itself, protected only by who may read the file.
    Plain,
    /// The seed wrapped with Windows' DPAPI for the account that wrote it.
    DpapiUser,
}

impl Protection {
    fn name(self) -> &'static str {
        match self {
            Protection::Plain => "plain",
            Protection::DpapiUser => "dpapi-user",
        }
    }

    fn named(name: &str) -> Option<Protection> {
        [Protection::Plain, Protection::DpapiUser]
            .into_iter()
            .find(|protection| protection.name() == name)
    }
}

/// The protection a key is written with on this platform.
#[cfg(windows)]
const WRITTEN: Protection = Protection::DpapiUser;
#[cfg(not(windows))]
const WRITTEN: Protection = Protection::Plain;

/// The form a key file was found in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Form {
    /// The first form: 64 hexadecimal digits and nothing else.
    Bare,
    /// The current form, with its protection.
    Named(Protection),
}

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
             stands for a user; delete it, or move it away, to play as a new guest",
            self.path.display()
        )
    }

    /// The seed in a key file's bytes, and the form it was in.
    fn decode(&self, bytes: &[u8]) -> Result<([u8; SEED_LEN], Form), String> {
        let text = std::str::from_utf8(bytes).map_err(|_| self.unreadable("not text"))?;
        if let Some(seed) = unhex(line(text)).and_then(|bytes| bytes.try_into().ok()) {
            return Ok((seed, Form::Bare));
        }
        let (first, rest) = text
            .split_once('\n')
            .ok_or_else(|| self.unreadable("not a guest key file"))?;
        let name = line(first)
            .strip_prefix(HEADER)
            .and_then(|rest| rest.strip_prefix(' '))
            .ok_or_else(|| {
                if first.starts_with("placewright guest key ") {
                    self.unreadable("it was written by a newer version of the game")
                } else {
                    self.unreadable("not a guest key file")
                }
            })?;
        let protection = Protection::named(name).ok_or_else(|| {
            self.unreadable(&format!(
                "it is protected as `{name}`, which this version of the game does not know"
            ))
        })?;
        let payload = unhex(line(rest)).ok_or_else(|| self.unreadable("damaged"))?;
        let seed = match protection {
            Protection::Plain => payload,
            Protection::DpapiUser => self.unwrap_dpapi(&payload)?,
        };
        let seed = seed
            .try_into()
            .map_err(|_| self.unreadable("the key is the wrong length"))?;
        Ok((seed, Form::Named(protection)))
    }

    #[cfg(windows)]
    fn unwrap_dpapi(&self, payload: &[u8]) -> Result<Vec<u8>, String> {
        crate::dpapi::unprotect(payload).map_err(|error| {
            format!(
                "the guest key in `{}` cannot be read: Windows protects it for the account \
                 and the computer that made it, and this is another, or the file is damaged \
                 ({error}). That happens when a save folder is copied to another computer or \
                 Windows account, or restored from a backup after Windows was reinstalled. It \
                 was left as it is, since it stands for a user: play from the account that \
                 made it to be that guest again, or delete the file to play as a new guest",
                self.path.display()
            )
        })
    }

    #[cfg(not(windows))]
    fn unwrap_dpapi(&self, _payload: &[u8]) -> Result<Vec<u8>, String> {
        Err(format!(
            "the guest key in `{}` cannot be read here: it was made on Windows and is \
             protected for the Windows account that made it. It was left as it is, since it \
             stands for a user: play on that computer to be that guest again, or delete the \
             file to play as a new guest",
            self.path.display()
        ))
    }

    /// The file's bytes for `seed` in the form this platform writes.
    fn encode(&self, seed: &[u8; SEED_LEN]) -> Result<Vec<u8>, String> {
        let payload = match WRITTEN {
            Protection::Plain => seed.to_vec(),
            Protection::DpapiUser => self.wrap_dpapi(seed)?,
        };
        Ok(format!("{HEADER} {}\n{}\n", WRITTEN.name(), hex(&payload)).into_bytes())
    }

    #[cfg(windows)]
    fn wrap_dpapi(&self, seed: &[u8; SEED_LEN]) -> Result<Vec<u8>, String> {
        crate::dpapi::protect(seed).map_err(|error| {
            format!(
                "cannot protect the guest key for `{}` with Windows' data protection: {error}",
                self.path.display()
            )
        })
    }

    #[cfg(not(windows))]
    fn wrap_dpapi(&self, _seed: &[u8; SEED_LEN]) -> Result<Vec<u8>, String> {
        unreachable!("only Windows writes keys wrapped with DPAPI")
    }

    /// Rewrites the file with `seed` in the form this platform writes: a new file beside
    /// it, then renamed over it, so that there is a whole key on disk at every moment.
    fn rewrite(&self, seed: &[u8; SEED_LEN]) -> Result<(), String> {
        let bytes = self.encode(seed)?;
        let name = self
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| KEY_FILE_NAME.to_owned());
        let temp = self
            .path
            .with_file_name(format!("{name}.{}.new", std::process::id()));
        let written = (|| {
            let _ = std::fs::remove_file(&temp);
            let mut file = new_file().open(&temp)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&temp, &self.path)?;
            #[cfg(unix)]
            if let Some(folder) = self.path.parent() {
                let _ = std::fs::File::open(folder).and_then(|folder| folder.sync_all());
            }
            Ok(())
        })();
        written.map_err(|error: std::io::Error| {
            let _ = std::fs::remove_file(&temp);
            format!("cannot rewrite `{}`: {error}", self.path.display())
        })
    }
}

/// Options that make a new file, never over one that is there, readable by its owner
/// alone on Unix.
fn new_file() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}

/// A line without its line end.
fn line(text: &str) -> &str {
    let text = text.strip_suffix('\n').unwrap_or(text);
    text.strip_suffix('\r').unwrap_or(text)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.is_empty() || !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len() / 2)
        .map(|index| u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).ok())
        .collect()
}

impl KeyStore for GuestKeyFile {
    fn load(&mut self) -> Result<Option<[u8; SEED_LEN]>, String> {
        match std::fs::read(&self.path) {
            Ok(bytes) => {
                let (seed, form) = self.decode(&bytes)?;
                if form != Form::Named(WRITTEN) {
                    // The key is good as it is; if it cannot be rewritten now, the old
                    // form is used, and the next run tries again.
                    let _ = self.rewrite(&seed);
                }
                Ok(Some(seed))
            }
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(self.unreadable(&error.to_string())),
        }
    }

    fn keep(&mut self, seed: [u8; SEED_LEN]) -> Result<[u8; SEED_LEN], String> {
        // Made before the file, so a failure leaves no empty file behind.
        let bytes = self.encode(&seed)?;
        let cannot = |error: std::io::Error| {
            format!(
                "cannot keep the guest key in `{}`: {error}",
                self.path.display()
            )
        };
        // Never over another run's key: that one may already stand for a user.
        let mut file = match new_file().open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                return self
                    .load()?
                    .ok_or_else(|| self.unreadable("it vanished as it was made"));
            }
            Err(error) => return Err(cannot(error)),
        };
        file.write_all(&bytes)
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
        assert_eq!(
            unhex(line(&format!("{}\n", hex(&seed)))),
            Some(seed.to_vec())
        );
        assert_eq!(
            unhex(line(&format!("{}\r\n", hex(&seed)))),
            Some(seed.to_vec())
        );
        assert_eq!(unhex(&hex(&seed)[1..]), None);
        assert_eq!(unhex(&"zz".repeat(SEED_LEN)), None);
        assert_eq!(unhex(&"é".repeat(SEED_LEN)), None);
        assert_eq!(unhex(""), None);
    }

    #[test]
    fn a_file_reads_back_in_the_form_it_was_written() {
        let file = GuestKeyFile::new("unused");
        let seed = [3; SEED_LEN];
        let bytes = file.encode(&seed).unwrap();
        let text = String::from_utf8(bytes.clone()).unwrap();
        assert!(
            text.starts_with(&format!("{HEADER} {}\n", WRITTEN.name())),
            "{text}"
        );
        assert_eq!(file.decode(&bytes).unwrap(), (seed, Form::Named(WRITTEN)));
        let bare = format!("{}\n", hex(&seed));
        assert_eq!(file.decode(bare.as_bytes()).unwrap(), (seed, Form::Bare));
        let plain = format!("{HEADER} plain\n{}\n", hex(&seed));
        assert_eq!(
            file.decode(plain.as_bytes()).unwrap(),
            (seed, Form::Named(Protection::Plain))
        );
    }

    #[test]
    fn a_file_in_another_form_is_an_error_that_says_so() {
        let file = GuestKeyFile::new("unused");
        let seed = hex(&[3; SEED_LEN]);
        for (text, says) in [
            (
                format!("placewright guest key 2 plain\n{seed}\n"),
                "newer version",
            ),
            (format!("{HEADER} sealed\n{seed}\n"), "`sealed`"),
            (format!("{HEADER} plain\n{}\n", &seed[2..]), "wrong length"),
            (format!("{HEADER} plain\nzz\n"), "damaged"),
            (format!("{HEADER} plain"), "not a guest key file"),
            ("hello\n".to_owned(), "not a guest key file"),
        ] {
            let error = file.decode(text.as_bytes()).unwrap_err();
            assert!(error.contains(says), "{text:?}: {error}");
        }
    }
}
