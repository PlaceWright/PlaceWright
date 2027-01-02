//! Where the developer's API keys, their payment provider's secrets and the tokens of the
//! hosts of their relays are remembered, for every project: the system's own credential store on Windows and macOS, and files only
//! the user can read elsewhere. They are never written to a project file. No part of the
//! packager is given an API key; it is given the provider's secret for a server's folder.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use crate::NamedKey;

/// Somewhere API keys are remembered, each under its name.
pub trait KeyStore {
    /// The keys remembered, in the order they were added.
    fn load(&self) -> Result<Vec<NamedKey>, String>;
    /// Remembers a key, in place of one of the same name.
    fn save(&self, key: &NamedKey) -> Result<(), String>;
    /// Forgets the key of a name; not an error when there is none.
    fn remove(&self, name: &str) -> Result<(), String>;
    /// Where that is, in words: `in Windows' Credential Manager`.
    fn place(&self) -> String;
}

/// Puts a key in a list, in place of one of the same name.
pub fn put(keys: &mut Vec<NamedKey>, key: &NamedKey) {
    match keys.iter_mut().find(|old| old.name == key.name) {
        Some(old) => *old = key.clone(),
        None => keys.push(key.clone()),
    }
}

/// One kind of thing remembered: the credential store's name for it, and its file.
#[derive(Clone, Copy)]
pub struct Kept {
    pub service: &'static str,
    pub file: &'static str,
}

pub const API_KEYS: Kept = Kept {
    service: "PlaceWright",
    file: "api-keys",
};
pub const PAYMENT_SECRETS: Kept = Kept {
    service: "PlaceWright payments",
    file: "payment-secrets",
};
pub const HOST_TOKENS: Kept = Kept {
    service: "PlaceWright relay hosts",
    file: "host-tokens",
};

/// The user's own store of a kind.
pub fn of_user(kept: Kept) -> Box<dyn KeyStore> {
    #[cfg(any(windows, target_os = "macos"))]
    return Box::new(System::new(kept.service));
    #[cfg(not(any(windows, target_os = "macos")))]
    match config_folder() {
        Some(folder) => Box::new(File::at(folder.join(kept.file))),
        None => Box::new(Held::default()),
    }
}

/// PlaceWright's folder among the user's configuration.
pub fn config_folder() -> Option<PathBuf> {
    let var = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path: &PathBuf| path.is_absolute())
    };
    let config = match cfg!(windows) {
        true => var("APPDATA"),
        false => var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|home| home.join(".config"))),
    };
    config.map(|config| config.join("PlaceWright"))
}

/// Keys remembered only while the program runs.
#[derive(Default)]
pub struct Held(RefCell<Vec<NamedKey>>);

impl KeyStore for Held {
    fn load(&self) -> Result<Vec<NamedKey>, String> {
        Ok(self.0.borrow().clone())
    }
    fn save(&self, key: &NamedKey) -> Result<(), String> {
        put(&mut self.0.borrow_mut(), key);
        Ok(())
    }
    fn remove(&self, name: &str) -> Result<(), String> {
        self.0.borrow_mut().retain(|key| key.name != name);
        Ok(())
    }
    fn place(&self) -> String {
        "until this window closes".to_owned()
    }
}

/// The system's credential store: Credential Manager on Windows, the keychain on macOS.
/// Each key is an entry of its own, as an entry holds little more than one key, and one
/// more entry lists their names.
#[cfg(any(windows, target_os = "macos"))]
pub struct System {
    service: String,
}

#[cfg(any(windows, target_os = "macos"))]
impl System {
    /// The store under a name of the program's own.
    pub fn new(service: &str) -> System {
        System {
            service: service.to_owned(),
        }
    }

    /// What the entry of a name holds, if there is one.
    fn read(&self, entry: &str) -> Result<Option<String>, String> {
        match self.entry(entry)?.get_secret() {
            Ok(bytes) => Ok(String::from_utf8(bytes).ok()),
            Err(keyring::v1::Error::NoEntry) => Ok(None),
            Err(error) => Err(said(error)),
        }
    }

    fn write(&self, entry: &str, text: &str) -> Result<(), String> {
        // As bytes: Windows takes 2560 of them, and would take half as much text.
        self.entry(entry)?.set_secret(text.as_bytes()).map_err(said)
    }

    fn delete(&self, entry: &str) -> Result<(), String> {
        match self.entry(entry)?.delete_credential() {
            Ok(()) | Err(keyring::v1::Error::NoEntry) => Ok(()),
            Err(error) => Err(said(error)),
        }
    }

    fn names(&self) -> Result<Vec<String>, String> {
        let text = self.read(NAMES)?.unwrap_or_default();
        Ok(text.lines().map(str::to_owned).collect())
    }

    fn entry(&self, name: &str) -> Result<keyring::v1::Entry, String> {
        keyring::v1::Entry::new(&self.service, name).map_err(said)
    }
}

/// The entry that lists the keys' names, one a line.
#[cfg(any(windows, target_os = "macos"))]
const NAMES: &str = "api-keys";

/// The entry of the key of a name.
#[cfg(any(windows, target_os = "macos"))]
fn entry_of(name: &str) -> String {
    format!("api-key {name}")
}

/// A store's error in words. One that carries what the store held is not printed, as
/// that may be the key.
#[cfg(any(windows, target_os = "macos"))]
fn said(error: keyring::v1::Error) -> String {
    use keyring::v1::Error;
    let why = match error {
        Error::PlatformFailure(why) | Error::NoStorageAccess(why) => why.to_string(),
        Error::TooLong(..) => "the key is longer than it takes".to_owned(),
        Error::NoDefaultStore => "it is not there".to_owned(),
        _ => "it holds something that is not a key".to_owned(),
    };
    format!("cannot use the system's credential store: {why}")
}

#[cfg(any(windows, target_os = "macos"))]
impl KeyStore for System {
    fn load(&self) -> Result<Vec<NamedKey>, String> {
        let mut keys = Vec::new();
        for name in self.names()? {
            if let Some(text) = self.read(&entry_of(&name))? {
                keys.extend(NamedKey::new(&name, &text).ok());
            }
        }
        Ok(keys)
    }
    fn save(&self, key: &NamedKey) -> Result<(), String> {
        self.write(&entry_of(&key.name), key.key.expose())?;
        let mut names = self.names()?;
        if !names.contains(&key.name) {
            names.push(key.name.clone());
            self.write(NAMES, &names.join("\n"))?;
        }
        Ok(())
    }
    fn remove(&self, name: &str) -> Result<(), String> {
        self.delete(&entry_of(name))?;
        let mut names = self.names()?;
        names.retain(|kept| kept != name);
        if names.is_empty() {
            self.delete(NAMES)
        } else {
            self.write(NAMES, &names.join("\n"))
        }
    }
    fn place(&self) -> String {
        if cfg!(windows) {
            "in Windows' Credential Manager".to_owned()
        } else {
            "in the keychain".to_owned()
        }
    }
}

/// A file in the user's configuration folder, which on Unix only the user can read: each
/// line a key, a space and its name.
pub struct File {
    path: PathBuf,
}

impl File {
    pub fn at(path: PathBuf) -> File {
        File { path }
    }

    fn write(&self, folder: &Path, keys: &[NamedKey]) -> std::io::Result<()> {
        std::fs::create_dir_all(folder)?;
        let part = self.path.with_extension("part");
        // A part left by a run cut short may have other permissions: start afresh.
        if part.exists() {
            std::fs::remove_file(&part)?;
        }
        let line = |key: &NamedKey| format!("{} {}\n", key.key.expose(), key.name);
        let lines: String = keys.iter().map(line).collect();
        placewright_native::files::write_secret(&part, lines.as_bytes())?;
        std::fs::rename(&part, &self.path)
    }

    /// Writes the keys; with none left there is no file.
    fn keep(&self, keys: &[NamedKey]) -> Result<(), String> {
        if keys.is_empty() {
            return match std::fs::remove_file(&self.path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    Err(self.failed("remove", &error))
                }
                _ => Ok(()),
            };
        }
        let folder = self.path.parent().unwrap_or(Path::new(""));
        self.write(folder, keys)
            .map_err(|error| self.failed("write", &error))
    }

    fn failed(&self, what: &str, error: &std::io::Error) -> String {
        format!("cannot {what} {}: {error}", self.path.display())
    }
}

impl KeyStore for File {
    fn load(&self) -> Result<Vec<NamedKey>, String> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(self.failed("read", &error)),
        };
        let line = |line: &str| {
            let (key, name) = line.split_once(' ')?;
            NamedKey::new(name, key).ok()
        };
        Ok(text.lines().filter_map(line).collect())
    }
    fn save(&self, key: &NamedKey) -> Result<(), String> {
        let mut keys = self.load()?;
        put(&mut keys, key);
        self.keep(&keys)
    }
    fn remove(&self, name: &str) -> Result<(), String> {
        let mut keys = self.load()?;
        keys.retain(|key| key.name != name);
        self.keep(&keys)
    }
    fn place(&self) -> String {
        format!("in {}", self.path.display())
    }
}
