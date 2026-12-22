//! Every asset downloaded, kept for the user and shared by all their projects.
//!
//! An asset's id always names the same content, as a changed asset is uploaded under a
//! new id, so a good copy is never fetched again. Each asset is two files, `<id>` with
//! its bytes and `<id>.record` with their size, SHA-256 and type. The record is written
//! last, and a copy is good only when its bytes match it, so one cut short or damaged is
//! as if it were not there.

use std::path::{Path, PathBuf};

use placewright_pack::Hash;
use placewright_packager::assets::FileType;

const RECORD: &str = "record";
const FIRST_LINE: &str = "placewright-asset 1";

/// A folder of downloaded assets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cache {
    folder: PathBuf,
}

fn record_text(bytes: &[u8]) -> String {
    format!(
        "{FIRST_LINE}\nsize {}\nsha256 {}\ntype {}\n",
        bytes.len(),
        Hash::of(bytes),
        FileType::of(bytes)
    )
}

impl Cache {
    pub fn at(folder: PathBuf) -> Cache {
        Cache { folder }
    }

    /// The user's own: `PlaceWright/assets` in `%LOCALAPPDATA%` on Windows,
    /// `~/Library/Caches` on macOS, and `$XDG_CACHE_HOME` or `~/.cache` elsewhere.
    pub fn of_user() -> Option<Cache> {
        let var = |name| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        let home = || var("HOME");
        let folder = if cfg!(windows) {
            var("LOCALAPPDATA")
        } else if cfg!(target_os = "macos") {
            home().map(|home| home.join("Library/Caches"))
        } else {
            var("XDG_CACHE_HOME").or_else(|| home().map(|home| home.join(".cache")))
        }?;
        Some(Cache::at(folder.join("PlaceWright").join("assets")))
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    fn paths(&self, id: u64) -> (PathBuf, PathBuf) {
        (
            self.folder.join(id.to_string()),
            self.folder.join(format!("{id}.{RECORD}")),
        )
    }

    /// The asset's bytes, if a good copy is here.
    pub fn get(&self, id: u64) -> Option<Vec<u8>> {
        let (data, record) = self.paths(id);
        let record = std::fs::read_to_string(record).ok()?;
        let bytes = std::fs::read(data).ok()?;
        (record == record_text(&bytes)).then_some(bytes)
    }

    /// Keeps an asset, in place of any copy already here.
    pub fn put(&self, id: u64, bytes: &[u8]) -> Result<(), String> {
        let (data, record) = self.paths(id);
        let failed = |path: &Path, error: std::io::Error| {
            format!("cannot write the asset cache's {}: {error}", path.display())
        };
        std::fs::create_dir_all(&self.folder).map_err(|error| failed(&self.folder, error))?;
        // Another PlaceWright may be keeping the same asset: each writes its own part.
        let part = self
            .folder
            .join(format!(".{id}.{}.part", std::process::id()));
        for (path, bytes) in [(&data, bytes), (&record, record_text(bytes).as_bytes())] {
            std::fs::write(&part, bytes).map_err(|error| failed(&part, error))?;
            std::fs::rename(&part, path).map_err(|error| failed(path, error))?;
        }
        Ok(())
    }

    /// The files that are the cache's own, by name.
    fn own(&self) -> Vec<PathBuf> {
        let is_own = |path: &PathBuf| {
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                return false;
            };
            let name = name.strip_prefix('.').unwrap_or(name);
            let (id, rest) = name.split_once('.').unwrap_or((name, ""));
            id.parse::<u64>().is_ok()
                && (rest.is_empty() || rest == RECORD || rest.ends_with("part"))
        };
        std::fs::read_dir(&self.folder)
            .map(|read| {
                read.flatten()
                    .map(|item| item.path())
                    .filter(is_own)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// How many assets are kept, and the bytes they take.
    pub fn size(&self) -> (usize, u64) {
        let own = self.own();
        let records = own
            .iter()
            .filter(|path| path.extension().is_some_and(|e| e == RECORD))
            .count();
        let bytes = own
            .iter()
            .filter_map(|path| path.metadata().ok())
            .map(|meta| meta.len())
            .sum();
        (records, bytes)
    }

    /// Drops every asset kept, and nothing else that is in the folder.
    pub fn clear(&self) -> Result<(), String> {
        for path in self.own() {
            std::fs::remove_file(&path)
                .map_err(|error| format!("cannot remove {}: {error}", path.display()))?;
        }
        Ok(())
    }
}
