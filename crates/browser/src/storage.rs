//! The guest key kept in the page's `localStorage`, so that a guest who loads the
//! page again is the same user, and beside it how the player chose to look.
//!
//! The item is the native key file's `plain` form: `placewright guest key 1 plain`, a
//! line end, the seed in 64 lower-case hexadecimal digits and a line end. An item that
//! is there but does not read is an error and is left as it is, since it stands for a
//! user; a key is written only where none is.

use placewright_login::{KeyStore, SEED_LEN};
use placewright_roles::hex;
use web_sys::Storage;

/// The item's name in the origin's storage.
pub const ITEM: &str = "placewright.guest-key";

/// The item that keeps how the player chose to look.
const LOOK: &str = "placewright.look";

/// What the player chose to look like in an earlier play, if they did and the page has
/// storage it may use.
pub fn look() -> Option<String> {
    LocalKeyStore::open().ok()?.storage.get_item(LOOK).ok()?
}

/// Keeps what the player chose to look like for the next play.
pub fn keep_look(look: &str) -> Result<(), String> {
    let kept = LocalKeyStore::open()?.storage.set_item(LOOK, look);
    kept.map_err(|error| format!("cannot keep your look: {error:?}"))
}

/// The item's first line.
const FORM: &str = "placewright guest key 1 plain";

/// The page's storage as a key store.
pub struct LocalKeyStore {
    storage: Storage,
}

impl LocalKeyStore {
    /// The origin's `localStorage`, or why there is none: a page whose storage is
    /// turned off, or an origin that is opaque.
    pub fn open() -> Result<LocalKeyStore, String> {
        let window = web_sys::window().ok_or("the page has no window")?;
        match window.local_storage() {
            Ok(Some(storage)) => Ok(LocalKeyStore { storage }),
            Ok(None) => Err("the page has no local storage".to_owned()),
            Err(error) => Err(format!(
                "the page's local storage is closed to it: {error:?}"
            )),
        }
    }

    fn read(&self) -> Result<Option<String>, String> {
        self.storage
            .get_item(ITEM)
            .map_err(|error| format!("cannot read the guest key: {error:?}"))
    }
}

impl KeyStore for LocalKeyStore {
    fn load(&mut self) -> Result<Option<[u8; SEED_LEN]>, String> {
        self.read()?.map(|text| parse(&text)).transpose()
    }

    fn keep(&mut self, seed: [u8; SEED_LEN]) -> Result<[u8; SEED_LEN], String> {
        if let Some(kept) = self.load()? {
            return Ok(kept);
        }
        self.storage
            .set_item(ITEM, &format(&seed))
            .map_err(|error| format!("cannot keep the guest key: {error:?}"))?;
        // What is there now: this seed, or one another tab kept in between.
        self.load()?
            .ok_or_else(|| "the guest key was not kept".to_owned())
    }
}

fn format(seed: &[u8; SEED_LEN]) -> String {
    format!("{FORM}\n{}\n", hex::encode(seed))
}

fn parse(text: &str) -> Result<[u8; SEED_LEN], String> {
    let unreadable = || {
        format!(
            "the guest key kept in this site's storage (`{ITEM}`) does not read; clear the \
             site's data to play as a new guest"
        )
    };
    let mut lines = text.split('\n');
    match lines.next() {
        Some(FORM) => {}
        Some(first) if first.starts_with("placewright guest key ") => {
            return Err(format!(
                "the guest key kept in this site's storage is of another form, `{first}`"
            ));
        }
        _ => return Err(unreadable()),
    }
    let digits = lines.next().ok_or_else(unreadable)?;
    if lines.next() != Some("") || lines.next().is_some() {
        return Err(unreadable());
    }
    hex::decode_array(digits).ok_or_else(unreadable)
}
