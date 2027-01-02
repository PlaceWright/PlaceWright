//! The wizard's Assets step, with no window: the assets the places name, the files the
//! project has for them, and fetching the rest.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use placewright_download::{
    Cache, Catalog, Downloader, Event, Failure, Fetching, Job, NamedKey, OpenCloud, Owner, Pace,
};
use placewright_packager::assets::{self, Asset, Files, Seen, Status};
use placewright_packager::{MadeId, PlaceReport, Project};
use placewright_payments::{Asks, Internet};

use crate::keys::{self, KeyStore};

/// What fetching assets needs of the machine: the downloader, the user's cache and
/// where their keys are remembered. A test gives stand-ins.
pub struct Services {
    pub downloader: Arc<dyn Downloader>,
    /// Where products and passes are looked up.
    pub catalog: Arc<dyn Catalog>,
    pub cache: Cache,
    pub keys: Box<dyn KeyStore>,
    /// Where the secrets of the payment provider are remembered.
    pub secrets: Box<dyn KeyStore>,
    /// Where the tokens of the relays' hosts are remembered.
    pub tokens: Box<dyn KeyStore>,
    pub pace: Pace,
    /// The way to the payment provider and to the relays' hosts.
    pub asks: Arc<dyn Asks>,
    /// How long a deployment waits before it asks again whether it is done.
    pub asks_again: Duration,
    /// The folder where what was ticked and pasted for Android is remembered, a file for each
    /// project; `None` remembers it until the window closes.
    pub notes: Option<PathBuf>,
}

impl Services {
    /// The user's own.
    pub fn of_user() -> Services {
        let service = Arc::new(OpenCloud::new());
        Services {
            downloader: service.clone(),
            catalog: service,
            cache: Cache::of_user()
                .unwrap_or_else(|| Cache::at(std::env::temp_dir().join("PlaceWright/assets"))),
            keys: keys::of_user(keys::API_KEYS),
            secrets: keys::of_user(keys::PAYMENT_SECRETS),
            tokens: keys::of_user(keys::HOST_TOKENS),
            pace: Pace::default(),
            asks: Arc::new(Internet::default()),
            asks_again: Duration::from_secs(2),
            notes: keys::config_folder().map(|folder| folder.join("android")),
        }
    }
}

/// How fetching an asset stands, since the project was opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fetch {
    /// It is being asked for.
    Asking,
    /// It came from the user's cache.
    Cached,
    /// It was downloaded.
    Downloaded,
    Failed(Failure),
}

/// How many assets stand each way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub all: usize,
    /// Those the project has a file for that the engine uses.
    pub used: usize,
    /// Those whose file the engine does not use.
    pub not_used: usize,
    /// Those with no file, or several.
    pub missing: usize,
    /// Those that were only possible, and that the developer says are none.
    pub skipped: usize,
    /// Those of the project's files that came from the cache.
    pub cached: usize,
    /// Those of the project's files that were downloaded.
    pub downloaded: usize,
}

/// A key being typed.
#[derive(Default)]
pub struct Typed {
    /// Whether the fields are shown beside keys already kept.
    pub open: bool,
    pub name: String,
    pub key: String,
}

/// The name a key is kept under when none is typed.
pub const DEFAULT_KEY_NAME: &str = "My account";

/// The step's state.
#[derive(Default)]
pub struct Assets {
    list: Vec<Asset>,
    /// How many assets the run now going, or the last, asked for, and how many of them
    /// have come or failed.
    run: (usize, usize),
    /// The ids asked for since the developer last asked for a download.
    asked: BTreeSet<u64>,
    /// The ids that had no file then, which are not of what the download brought.
    before: BTreeSet<u64>,
    /// Whether the developer stopped it.
    stopped: bool,
    unnamed: Vec<String>,
    made: Vec<MadeId>,
    refused_ids: Vec<String>,
    seen: Seen,
    /// The assets folder whose files have been read, so that looking at it is quick.
    read_folder: Option<PathBuf>,
    fetched: BTreeMap<u64, Fetch>,
    running: Option<Fetching>,
    pub(crate) services: Option<Services>,
    keys: Vec<NamedKey>,
    /// The payment provider's secrets that are remembered, for every project.
    pub(crate) secrets: Vec<NamedKey>,
    /// The tokens of the relays' hosts that are remembered, for every project.
    pub(crate) tokens: Vec<NamedKey>,
    /// The names of the keys the service refused when they were last asked with.
    refused: BTreeSet<String>,
    /// The key being typed and its name, until it is kept.
    pub(crate) typed: Typed,
    /// The ids being typed or pasted, until they are added to the project.
    pub(crate) typed_ids: String,
}

impl Assets {
    /// The step for another project: what was fetched for the last one is let go.
    pub(crate) fn start_again(&mut self) {
        let old = std::mem::take(self);
        self.services = old.services;
        self.keys = old.keys;
        self.secrets = old.secrets;
        self.tokens = old.tokens;
        self.refused = old.refused;
    }

    /// Takes what the machine gives, and the keys it remembers.
    pub(crate) fn set_services(&mut self, services: Services) -> Result<(), String> {
        let (keys, secrets) = (services.keys.load(), services.secrets.load());
        let tokens = services.tokens.load();
        self.services = Some(services);
        self.keys = keys?;
        self.secrets = secrets?;
        self.tokens = tokens?;
        Ok(())
    }

    /// The assets the places name and the folder holds, by id.
    pub fn list(&self) -> &[Asset] {
        &self.list
    }

    /// The files in the folder that are named for no asset.
    pub fn unnamed(&self) -> &[String] {
        &self.unnamed
    }

    /// The lines of scripts that make an asset's id as they run, with why it cannot be
    /// told.
    pub fn made(&self) -> &[MadeId] {
        &self.made
    }

    /// The numbers in scripts looked at as ids and not taken for them, with why.
    pub fn refused_ids(&self) -> &[String] {
        &self.refused_ids
    }

    /// How fetching an asset stands, if it was fetched or tried.
    pub fn fetch_of(&self, asset: &Asset) -> Option<&Fetch> {
        self.fetched.get(&asset.id()?)
    }

    pub fn cache(&self) -> Option<&Cache> {
        self.services.as_ref().map(|services| &services.cache)
    }

    /// The keys to ask with, in the order they were added.
    pub fn keys(&self) -> &[NamedKey] {
        &self.keys
    }

    /// Whether the service refused the key of a name when it was last asked with.
    pub fn is_refused(&self, name: &str) -> bool {
        self.refused.contains(name)
    }

    /// Whose the assets no key may have are, where that is known, with how many of each.
    pub fn owners_without_a_key(&self) -> Vec<(Owner, usize)> {
        let mut owners = BTreeMap::new();
        for asset in &self.list {
            if let (Status::Missing, Some(Fetch::Failed(Failure::NotPermitted(Some(owner))))) =
                (&asset.status, self.fetch_of(asset))
            {
                *owners.entry(owner.clone()).or_default() += 1;
            }
        }
        owners.into_iter().collect()
    }

    /// Where the keys are remembered, in words.
    pub fn key_place(&self) -> Option<String> {
        self.services.as_ref().map(|s| s.keys.place())
    }

    /// How far the run now going is: the assets done, and all it asked for.
    pub fn progress(&self) -> (usize, usize) {
        self.run
    }

    pub fn is_fetching(&self) -> bool {
        self.running.is_some()
    }

    pub fn counts(&self) -> Counts {
        let mut counts = Counts::default();
        for asset in &self.list {
            // What the engine has its own of is not the developer's to see to.
            if matches!(asset.status, Status::Ours(_) | Status::SetAside(_)) {
                continue;
            }
            counts.all += 1;
            match (&asset.status, asset.packed()) {
                (Status::Skipped, _) => counts.skipped += 1,
                (_, Some(Ok(_))) => counts.used += 1,
                (_, Some(Err(_))) => counts.not_used += 1,
                // A union's file is packed as the mesh made of it.
                (Status::Supplied(_), None) => counts.used += 1,
                _ => counts.missing += 1,
            }
            match self.fetch_of(asset) {
                Some(Fetch::Cached) => counts.cached += 1,
                Some(Fetch::Downloaded) => counts.downloaded += 1,
                _ => {}
            }
        }
        counts
    }

    /// Whether a folder's files have yet to be read for the first time, which takes long
    /// for a folder of many.
    pub(crate) fn is_unread(&self, folder: &Path) -> bool {
        self.read_folder.as_deref() != Some(folder)
    }

    /// Takes the files of a folder as read.
    pub(crate) fn take_read(&mut self, folder: PathBuf, seen: Seen) {
        self.seen.take(seen);
        self.read_folder = Some(folder);
    }

    /// Looks again at what the places name and what the folder holds. A project with no
    /// file yet has no folder.
    pub(crate) fn look(
        &mut self,
        project: &Project,
        saved: bool,
        places: &[PlaceReport],
    ) -> Result<(), String> {
        if saved {
            self.read_folder = Some(project.assets_folder());
        }
        let uses = assets::uses(project, places);
        let files = if saved {
            Files::of(project, &mut self.seen)
        } else {
            Ok(Files::default())
        };
        let (files, result) = match files {
            Ok(files) => (files, Ok(())),
            Err(why) => (Files::default(), Err(why)),
        };
        self.list = assets::list(project, &uses, &files);
        self.made = assets::made(project, places);
        self.made.extend(files.made());
        // Every file of the folder is in the packs, so a path needs nothing of the developer.
        self.made.retain(|made| !made.path);
        self.refused_ids = assets::refused(project, places);
        self.refused_ids.extend(files.refused());
        self.unnamed = files.unnamed;
        result
    }

    /// The ids with no file that fetching would ask for. One refused for good is asked
    /// for again only by a retry.
    pub fn wanted(&self, retry: bool) -> Vec<u64> {
        let missing = self
            .list
            .iter()
            .filter(|asset| asset.status == Status::Missing);
        missing
            .filter_map(Asset::id)
            .filter(|id| match self.fetched.get(id) {
                Some(Fetch::Failed(why)) => retry || !why.is_definite(),
                _ => true,
            })
            .collect()
    }

    /// The ids that the files a download brought need in their turn, and that have not
    /// been asked for: a model names its images, a decal its one, a font family its files
    /// and a union its parts.
    pub(crate) fn needed_next(&self) -> Vec<u64> {
        if self.asked.is_empty() || self.stopped {
            return Vec::new();
        }
        let mut next = self.wanted(false);
        next.retain(|id| !self.asked.contains(id) && !self.before.contains(id));
        next
    }

    /// How many assets with no file were tried and failed.
    pub fn failed(&self) -> usize {
        let failed = |asset: &&Asset| {
            asset.status == Status::Missing
                && matches!(self.fetch_of(asset), Some(Fetch::Failed(_)))
        };
        self.list.iter().filter(failed).count()
    }

    /// Starts fetching `ids` into `folder`; `more` when it goes on with what the last run
    /// brought.
    pub(crate) fn start(
        &mut self,
        ids: Vec<u64>,
        folder: PathBuf,
        again: bool,
        more: bool,
    ) -> Result<(), String> {
        let Some(services) = &self.services else {
            return Err("this window was started with nothing to download with".to_owned());
        };
        if self.running.is_some() {
            return Err("assets are being downloaded already".to_owned());
        }
        for id in &ids {
            self.fetched.remove(id);
        }
        self.refused.clear();
        self.run = (0, ids.len());
        self.stopped = false;
        if !more {
            self.asked.clear();
            self.before = self.wanted(true).into_iter().collect();
        }
        self.asked.extend(&ids);
        let job = Job {
            ids,
            folder,
            cache: services.cache.clone(),
            keys: self.keys.clone(),
            again,
        };
        let downloader = Arc::clone(&services.downloader);
        self.running = Some(Fetching::start(job, downloader, services.pace));
        Ok(())
    }

    /// Takes what fetching has done since the last call: whether a file came, and
    /// whether it is over just now.
    pub(crate) fn poll(&mut self) -> (bool, bool) {
        let Some(running) = &mut self.running else {
            return (false, false);
        };
        let (events, over) = running.poll();
        let mut came = false;
        for event in events {
            let (id, fetch) = match event {
                Event::Started(id) => (id, Fetch::Asking),
                Event::Cached(id) => (id, Fetch::Cached),
                Event::Downloaded(id) => (id, Fetch::Downloaded),
                Event::Failed(id, why) => (id, Fetch::Failed(why)),
                Event::KeyRefused(name) => {
                    self.refused.insert(name);
                    continue;
                }
            };
            if matches!(fetch, Fetch::Cached | Fetch::Downloaded) {
                self.seen.forget(id);
                came = true;
            }
            if fetch != Fetch::Asking {
                self.run.0 = (self.run.0 + 1).min(self.run.1);
            }
            self.fetched.insert(id, fetch);
        }
        if over {
            self.running = None;
            // A run that was stopped leaves nothing being asked for.
            self.fetched.retain(|_, fetch| *fetch != Fetch::Asking);
        }
        (came, over)
    }

    pub(crate) fn stop(&mut self) {
        self.stopped = true;
        if let Some(running) = &self.running {
            running.stop();
        }
    }

    /// Copies a file into the folder as an asset's.
    pub(crate) fn attach(&mut self, folder: &Path, id: u64, file: &Path) -> Result<(), String> {
        assets::attach(folder, id, file)?;
        self.seen.forget(id);
        self.fetched.remove(&id);
        Ok(())
    }

    /// Copies a file into the folder as the one for a reference that names no id.
    pub(crate) fn attach_named(
        &mut self,
        folder: &Path,
        reference: &str,
        file: &Path,
    ) -> Result<(), String> {
        let kept = assets::attach_named(folder, reference, file)?;
        self.seen.forget_file(&kept);
        Ok(())
    }

    /// Remembers the key typed, for every project, in place of one of the same name.
    /// Gives its name.
    pub(crate) fn keep_key(&mut self) -> Result<String, String> {
        // With no name typed the key takes the one the field shows as its hint.
        let key = NamedKey::new(&self.name_typed(), &self.typed.key)?;
        if let Some(services) = &self.services {
            services.keys.save(&key)?;
        }
        keys::put(&mut self.keys, &key);
        self.refused.remove(&key.name);
        self.typed = Typed::default();
        Ok(key.name)
    }

    /// The name the key typed is kept under: the one typed, or one no kept key has.
    pub(crate) fn name_typed(&self) -> String {
        let typed = self.typed.name.trim();
        if !typed.is_empty() {
            return typed.to_owned();
        }
        let taken = |name: &str| self.keys.iter().any(|key| key.name == name);
        if !taken(DEFAULT_KEY_NAME) {
            return DEFAULT_KEY_NAME.to_owned();
        }
        (2..)
            .map(|n| format!("Key {n}"))
            .find(|name| !taken(name))
            .unwrap_or_default()
    }

    /// Whether a key is typed and not yet kept.
    pub(crate) fn key_is_typed(&self) -> bool {
        !self.typed.key.trim().is_empty()
    }

    pub(crate) fn remove_key(&mut self, name: &str) -> Result<(), String> {
        if let Some(services) = &self.services {
            services.keys.remove(name)?;
        }
        self.keys.retain(|key| key.name != name);
        self.refused.remove(name);
        Ok(())
    }
}
