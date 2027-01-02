//! Sending the project's assets to Roblox, for who wants them there: what would be sent, to
//! whom, and how it goes. Nothing is sent before the person says so, and the key is kept by
//! [`placewright_download::keys`] and nowhere else.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

use placewright_download::keys::{self, KeyStore};
use placewright_download::{Fetching, NamedKey, OpenCloud};
use placewright_native::asset_lock;
use placewright_project::game::game_name;
use placewright_upload::{start, Event, Item, Job, Pace, Service, State as Stands, Summary, To};

use super::helper::Wish;
use super::Assets;
use crate::output::Level;
use crate::state::State;

/// What a key is called until the person calls it something else.
const KEY_NAME: &str = "My account";

type Store = Arc<dyn Fn() -> Box<dyn KeyStore> + Send + Sync>;

/// Where files are sent and where the keys are kept. A test has its own.
#[derive(Clone)]
pub struct Means {
    /// Gives the store of the person's keys, on whichever thread asks it.
    pub keys: Store,
    pub service: Arc<dyn Service>,
    pub pace: Pace,
}

impl Means {
    /// The person's own keys, and the service itself.
    pub fn of_user() -> Means {
        Means {
            keys: Arc::new(|| keys::of_user(keys::API_KEYS)),
            service: Arc::new(OpenCloud::new()),
            pace: Pace::default(),
        }
    }
}

/// The keys as the store has them, and where that is, in words.
type Stored = Result<(Vec<NamedKey>, String), String>;

/// An upload that is under way, or was the last.
pub struct Run {
    pub to: To,
    /// The folder of the project it is of.
    pub project: String,
    /// How many files there are to send.
    pub count: usize,
    pub uploaded: usize,
    /// The file that is being sent.
    pub sending: Option<String>,
    pub stopping: bool,
    /// How it ended, once it has.
    pub ended: Option<Result<Summary, String>>,
    fetching: Option<Fetching<Event>>,
}

impl Run {
    pub fn is_going(&self) -> bool {
        self.fetching.is_some()
    }
}

#[derive(Default)]
pub struct Uploading {
    /// What it works with. `None` where nothing is to be sent, as in a window nobody sees.
    means: Option<Means>,
    /// Whether its window is open.
    pub open: bool,
    /// The keys that are kept, once they were asked for.
    pub(crate) keys: Option<Stored>,
    coming: Option<Receiver<Stored>>,
    /// The key being given, and what it is to be called.
    pub(crate) typed: String,
    pub(crate) name: String,
    /// Why what was typed is no key.
    pub(crate) refused: Option<String>,
    /// Who is to own the assets, as it was typed. Until then it is whom the project has
    /// uploaded to, if that is one.
    pub(crate) group: bool,
    pub(crate) owner: Option<String>,
    /// Those that were ticked or not by hand.
    pub(crate) ticked: BTreeMap<String, bool>,
    /// What was typed as the id of a file that may be there.
    pub(crate) known: BTreeMap<String, String>,
    asked: Option<To>,
    pub run: Option<Run>,
    /// The editor is to be closed once the upload has stopped.
    quits: bool,
    /// What came of the last export.
    pub(crate) exported: Option<(Level, String)>,
}

/// A whole number above 0, as an id is.
fn id_of(text: &str) -> Option<u64> {
    let text = text.trim().trim_start_matches("rbxassetid://");
    text.parse().ok().filter(|id| *id > 0)
}

impl Uploading {
    pub fn set_means(&mut self, means: Means) {
        self.means = Some(means);
    }

    pub fn has_means(&self) -> bool {
        self.means.is_some()
    }

    /// The same with nothing of the project that was open. An upload goes on.
    pub(super) fn of_another(self) -> Uploading {
        Uploading {
            means: self.means,
            keys: self.keys,
            coming: self.coming,
            run: self.run,
            quits: self.quits,
            ..Uploading::default()
        }
    }

    pub fn is_going(&self) -> bool {
        self.run.as_ref().is_some_and(Run::is_going)
    }

    pub(super) fn waits(&self) -> bool {
        self.coming.is_some() || self.is_going()
    }

    /// Who was typed as the owner.
    pub fn to(&self) -> Option<To> {
        let id = id_of(self.owner.as_ref()?)?;
        Some(match self.group {
            true => To::Group(id),
            false => To::User(id),
        })
    }

    /// Asks the store something on a thread: it may have the system ask the person first.
    fn with_keys(
        &mut self,
        does: impl FnOnce(&dyn KeyStore) -> Result<(), String> + Send + 'static,
    ) {
        let Some(means) = &self.means else {
            return;
        };
        let store = Arc::clone(&means.keys);
        let (send, coming) = mpsc::channel();
        let work = move || {
            let store = store();
            let done = does(&*store).and_then(|()| Ok((store.load()?, store.place())));
            // The editor may be closed by now.
            let _ = send.send(done);
        };
        let started = std::thread::Builder::new()
            .name("keys".to_owned())
            .spawn(work);
        match started {
            Ok(_) => self.coming = Some(coming),
            Err(why) => self.keys = Some(Err(format!("the keys cannot be read: {why}"))),
        }
    }

    /// Keeps the key that was typed, which is then in the box no more.
    pub(crate) fn keep_key(&mut self) {
        if self.coming.is_some() {
            return;
        }
        match NamedKey::new(&self.name, &self.typed) {
            Ok(key) => {
                self.refused = None;
                self.typed.clear();
                self.with_keys(move |store| store.save(&key));
            }
            Err(why) => self.refused = Some(why.to_owned()),
        }
    }

    pub(crate) fn forget_key(&mut self, name: &str) {
        if self.coming.is_none() {
            let name = name.to_owned();
            self.with_keys(move |store| store.remove(&name));
        }
    }

    pub(crate) fn close(&mut self) {
        self.open = false;
        self.typed.clear();
        self.refused = None;
    }

    /// Asks it to stop: what is being sent is waited for, and nothing more is sent.
    pub fn stop(&mut self) {
        if let Some(run) = &mut self.run {
            if let Some(fetching) = &run.fetching {
                fetching.stop();
                run.stopping = true;
            }
        }
    }
}

/// What is to become of a file, as its line in the window has it.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    /// It can be ticked, to be sent.
    Sends { ticked: bool },
    /// It was on its way when that was interrupted: it is sent again if it is ticked, or
    /// its id is given.
    Unsure { ticked: bool },
    /// It was sent, and is asked after.
    AskedAfter,
    /// It cannot be sent.
    Not,
}

impl Assets {
    /// What is shown of a file in the upload window. `None` for one that is there as it is
    /// here, and for one that is only kept beside another.
    pub fn line(&self, item: &Item, used: bool) -> Option<Line> {
        if item.beside.is_some() {
            return None;
        }
        let ticks = self.uploading.ticked.get(&item.file).copied();
        match &item.state {
            Stands::Uploaded { reviewing: false } => None,
            Stands::Uploaded { reviewing: true } | Stands::Waiting => Some(Line::AskedAfter),
            Stands::MayHaveArrived => Some(Line::Unsure {
                ticked: ticks.unwrap_or(false),
            }),
            // Of what Roblox takes no such file of, only what the game needs there is told.
            Stands::NotTaken(_) => used.then_some(Line::Not),
            Stands::NotUploaded | Stands::Changed => Some(Line::Sends {
                ticked: ticks.unwrap_or(used),
            }),
            Stands::Refused(_) => Some(Line::Sends {
                ticked: ticks.unwrap_or(false),
            }),
        }
    }

    /// The files of the upload window, by where each is in [`stands`](Self::stands), with what
    /// is shown of it.
    pub fn lines(&self) -> Vec<(usize, Line)> {
        let Some((_, items)) = self.stands() else {
            return Vec::new();
        };
        let used = |item: &Item| self.looked.used.contains(&item.file);
        let line = |(at, item)| Some((at, self.line(item, used(item))?));
        items.iter().enumerate().filter_map(line).collect()
    }

    /// Where the files stand with the owner who is chosen.
    pub fn stands(&self) -> Option<(To, &[Item])> {
        let (to, items) = self.looked.stands.as_ref()?;
        (self.uploading.to() == Some(*to)).then_some((*to, items))
    }

    /// The id that was typed for a file that may be there.
    pub(crate) fn known(&self, file: &str) -> Option<u64> {
        id_of(self.uploading.known.get(file)?)
    }

    /// What is sent, and what would be asked after, as it is ticked now.
    fn job(&self) -> Option<(Job, usize)> {
        let (to, all) = self.stands()?;
        let mut items = Vec::new();
        let (mut anew, mut known, mut count) = (BTreeSet::new(), BTreeMap::new(), 0);
        for (at, line) in self.lines() {
            let item = &all[at];
            match line {
                Line::Sends { ticked: true } | Line::Unsure { ticked: true } => {
                    count += 1;
                    if !item.is_to_send() {
                        anew.insert(item.file.clone());
                    }
                }
                Line::Unsure { ticked: false } => {
                    let Some(id) = self.known(&item.file) else {
                        continue;
                    };
                    known.insert(item.file.clone(), id);
                }
                Line::AskedAfter => {}
                Line::Sends { ticked: false } | Line::Not => continue,
            }
            items.push(item.clone());
        }
        let keys = self.uploading.keys.as_ref()?.as_ref().ok()?.0.clone();
        let job = Job {
            lock: asset_lock::beside(self.game()?),
            to,
            keys,
            items,
            anew,
            known,
        };
        Some((job, count))
    }

    fn project_name(&self) -> String {
        self.game().map_or_else(String::new, game_name)
    }
}

impl State {
    /// Opens the window to upload from.
    pub fn open_upload(&mut self) {
        let uploading = &mut self.assets.uploading;
        uploading.open = true;
        if uploading.name.is_empty() {
            uploading.name = KEY_NAME.to_owned();
        }
        if uploading.coming.is_none() && !matches!(uploading.keys, Some(Ok(_))) {
            uploading.with_keys(|_| Ok(()));
        }
    }

    /// Sends what is ticked, as the person said.
    pub fn upload(&mut self) {
        if self.assets.uploading.is_going() {
            return;
        }
        let Some((job, count)) = self.assets.job() else {
            return;
        };
        let Some(means) = self.assets.uploading.means.clone() else {
            return;
        };
        let (to, project) = (job.to, self.assets.project_name());
        self.assets.uploading.run = Some(Run {
            to,
            project,
            count,
            uploaded: 0,
            sending: None,
            stopping: false,
            ended: None,
            fetching: Some(start(job, means.service, means.pace)),
        });
        // It is asked for anew each time.
        self.assets.uploading.ticked.clear();
        self.assets.uploading.known.clear();
    }

    /// Whether the editor is to wait with closing until an upload has stopped. Who asks a
    /// second time is not held up.
    pub(crate) fn waits_to_quit(&mut self) -> bool {
        let uploading = &mut self.assets.uploading;
        if !uploading.is_going() || uploading.quits {
            return false;
        }
        uploading.stop();
        uploading.quits = true;
        uploading.open = true;
        true
    }

    /// Hears how an upload goes, and of the keys.
    pub(super) fn tick_upload(&mut self) {
        let assets = &mut self.assets;
        let uploading = &mut assets.uploading;
        if let Some(stored) = uploading.coming.as_ref().map(Receiver::try_recv) {
            if stored != Err(mpsc::TryRecvError::Empty) {
                uploading.coming = None;
                let stopped = || Err("the keys cannot be read".to_owned());
                uploading.keys = Some(stored.unwrap_or_else(|_| stopped()));
                assets.heard += 1;
            }
        }
        // Whom the project has uploaded to is whom it uploads to again.
        if uploading.owner.is_none() {
            if let [only] = assets.looked.owners[..] {
                let (group, id) = match only {
                    To::User(id) => (false, id),
                    To::Group(id) => (true, id),
                };
                (uploading.group, uploading.owner) = (group, Some(id.to_string()));
            }
        }
        if uploading.open && uploading.asked != uploading.to() {
            uploading.asked = uploading.to();
            let to = uploading.asked;
            assets.wish(Wish::Stands(to));
        }
        self.hear_upload();
    }

    fn hear_upload(&mut self) {
        let Some(run) = &mut self.assets.uploading.run else {
            return;
        };
        let Some(fetching) = &mut run.fetching else {
            return;
        };
        let (events, over) = fetching.poll();
        self.assets.heard += events.len() as u64;
        for event in events {
            match event {
                Event::Sending(file) => run.sending = Some(file),
                Event::Sent(_) => run.sending = None,
                Event::Uploaded(file, id) => {
                    run.uploaded += 1;
                    let words = format!("{file} is rbxassetid://{id}");
                    self.output.say(Level::Plain, words);
                }
                Event::Ended(ended) => run.ended = Some(ended),
            }
        }
        if !over {
            return;
        }
        run.fetching = None;
        run.sending = None;
        let ended = run
            .ended
            .get_or_insert_with(|| Err("it stopped by itself".to_owned()));
        let (level, words) = match ended {
            Ok(summary) => {
                let there = summary.uploaded.len();
                let level = match summary.is_whole() {
                    true => Level::Plain,
                    false => Level::Warning,
                };
                (level, format!("uploaded to {}: {there}", run.to))
            }
            Err(why) => (Level::Error, format!("not uploaded: {why}")),
        };
        let more = ended.as_ref().map(ended_for).unwrap_or_default();
        self.output.say(level, words);
        for line in more {
            self.output.say(Level::Warning, line);
        }
        self.assets.heard += 1;
        let to = self.assets.uploading.to();
        self.assets.wish(Wish::Stands(to));
        if std::mem::take(&mut self.assets.uploading.quits) {
            self.quit();
        }
    }
}

/// Where each file that is not there is, and why, in words: how a run ended for it.
pub fn ended_for(summary: &Summary) -> Vec<String> {
    let refused = summary.refused.iter();
    let refused = refused.map(|(file, why)| format!("{file} was refused: {why}"));
    let failed = summary
        .failed
        .iter()
        .map(|(file, why)| format!("{file}: {why}"));
    let waiting = summary.waiting.iter();
    let waiting = waiting.map(|file| format!("{file} was sent, and Roblox is not done with it"));
    let unsure = summary.unsure.iter();
    let unsure = unsure.map(|file| {
        format!("{file} may be there or not. Look for it among your creations on Roblox")
    });
    let left = summary
        .left
        .iter()
        .map(|file| format!("{file} was not sent"));
    let stopped = summary.stopped.iter().cloned();
    let all = stopped.chain(refused).chain(failed).chain(waiting);
    all.chain(unsure).chain(left).collect()
}
