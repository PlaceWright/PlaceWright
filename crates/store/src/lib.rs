//! The data store in a SQLite file, through `sqlx`; the identity role's user records
//! in another; and a native client's guest key in a file.
//!
//! This crate is native only: it uses files and threads, and the browser client
//! links none of it. It touches the disk only at the database files and the key file
//! it is given and the files SQLite keeps beside them.
//!
//! Nothing a [`DataStore`] does may wait, and a query does, so each store has a
//! thread of its own that owns a current-thread `tokio` runtime and the connection.
//! A request crosses to it on a channel and its reply comes back on another, for the
//! next `poll` to hand out. The store itself never touches `tokio`, so it may be
//! used from inside a runtime as well as outside one.
//!
//! The design is in `.claude/docs/design/data-store.md`.

use std::path::{Path, PathBuf};

use placewright_native::files::make_folder;
use placewright_native::worker::StoreWorker;
use placewright_roles::{DataError, DataRequest, DataResult, DataStore, RequestId};

mod data;
#[cfg(windows)]
mod dpapi;
mod key;
mod sqlite;
mod users;

pub use key::{guest_key, GuestKeyFile, KEY_FILE_NAME};
pub use users::{SqliteUserRecords, USERS_FILE_NAME};

use data::{Records, SCHEMA};
use sqlite::{not_opened, run_on_file};

/// The file name of the data store in a save folder.
pub const FILE_NAME: &str = "data.sqlite";

/// The folder a game named `name` saves in, in the user's own application data:
/// `%APPDATA%` on Windows, `~/Library/Application Support` on macOS, and
/// `$XDG_DATA_HOME` or `~/.local/share` elsewhere. `None` if the platform does not
/// say where that is.
pub fn save_folder(name: impl AsRef<Path>) -> Option<PathBuf> {
    let from = |var: &str| std::env::var_os(var).filter(|value| !value.is_empty());
    let base = if cfg!(windows) {
        PathBuf::from(from("APPDATA")?)
    } else if cfg!(target_os = "macos") {
        PathBuf::from(from("HOME")?).join("Library/Application Support")
    } else {
        match from("XDG_DATA_HOME") {
            Some(data) => PathBuf::from(data),
            None => PathBuf::from(from("HOME")?).join(".local/share"),
        }
    };
    Some(base.join(name))
}

/// Where a place opened from a file saves when no folder is given:
/// `PlaceWright/<place file name>`, without its extension, in the user's own
/// application data.
pub fn place_save_folder(place: &str) -> Result<PathBuf, String> {
    let name = Path::new(place).file_stem().unwrap_or_default();
    save_folder(Path::new("PlaceWright").join(name))
        .ok_or_else(|| "there is no folder to save in: give one with `--save`".to_owned())
}

/// A data store kept in one SQLite file.
///
/// It is `Send`, so a game server that runs on a thread of its own can be given
/// one. Dropping it carries out the requests already made, then stops its thread and
/// closes the file, and waits for all of that.
pub struct SqliteDataStore {
    worker: StoreWorker<DataRequest>,
    path: PathBuf,
}

impl SqliteDataStore {
    /// Opens the store in a file, making the file and its schema if they are not
    /// there. The folder must exist. This waits for the file to be open, so that a
    /// file that cannot be used is an error here and not in every reply.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, DataError> {
        let path = path.as_ref().to_owned();
        let in_thread = path.clone();
        let stopped = "the store's thread stopped";
        let worker = StoreWorker::open("placewright-store", stopped, move |opened, requests| {
            run_on_file(&in_thread, &SCHEMA, opened, |runtime, connection| {
                let mut records = Records::default();
                requests.answer_each(|request| {
                    runtime.block_on(records.carry_out(connection, request))
                });
            });
        })
        .map_err(|error| {
            DataError::Failed(not_opened(&path, "the store's thread", stopped, error))
        })?;
        Ok(SqliteDataStore { worker, path })
    }

    /// Opens the store in its file in a save folder, making the folder if it is not
    /// there.
    pub fn open_in(folder: impl AsRef<Path>) -> Result<Self, DataError> {
        let folder = folder.as_ref();
        make_folder(folder).map_err(DataError::Failed)?;
        Self::open(folder.join(FILE_NAME))
    }

    /// The file the store is kept in.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl DataStore for SqliteDataStore {
    fn request(&mut self, request: DataRequest) -> RequestId {
        self.worker.request(request)
    }

    fn poll(&mut self) -> Vec<(RequestId, DataResult)> {
        self.worker.poll()
    }
}
