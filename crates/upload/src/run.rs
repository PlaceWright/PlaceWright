//! Sends files and waits for what comes of them.
//!
//! What is about to be sent is in the record before it is, and the operation's name as soon
//! as there is one. So whatever moment the program is stopped at, the next run asks after
//! what arrived and does not send it again. Of the one file that was on its way at that
//! moment nobody can say whether it arrived, as the service has no way to ask: it is left
//! until the developer says.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use placewright_download::{
    ApiKey, Downloader, Failure, Fetching, NamedKey, OfUpload, Outcome, OwnerId, Parcel, Review,
    Unsent, Uploader, SCOPE,
};
use placewright_native::asset_lock::{Lock, Sent, Stage, To};
use sha2::{Digest, Sha256};

use crate::guard::Guard;
use crate::mesh;
use crate::plan::{Item, State, LARGEST};

/// Where files are sent, and where the model a mesh became is read from.
pub trait Service: Uploader + Downloader {}

impl<T: Uploader + Downloader> Service for T {}

/// What to send.
#[derive(Clone, Debug)]
pub struct Job {
    /// The project's `assets.lock.toml`.
    pub lock: PathBuf,
    pub to: To,
    /// The keys, tried in turn.
    pub keys: Vec<NamedKey>,
    /// The files chosen, by [`items`](crate::items). Those that are there as they are here
    /// are passed over.
    pub items: Vec<Item>,
    /// Those of them to send again though Roblox refused them, or though they may be there
    /// already.
    pub anew: BTreeSet<String>,
    /// The ids of those of them that the developer knows to be there.
    pub known: BTreeMap<String, u64>,
}

/// How long to wait for what.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    /// The wait before an operation is asked about a second time, which doubles each time.
    pub first: Duration,
    /// The longest it gets, and the longest wait the service may ask for.
    pub longest: Duration,
    /// How many times an operation is asked about before it is left for the next run.
    pub rounds: usize,
}

impl Default for Pace {
    fn default() -> Pace {
        Pace {
            first: Duration::from_secs(1),
            longest: Duration::from_secs(60),
            rounds: 10,
        }
    }
}

impl Pace {
    fn wait(&self, before: usize) -> Duration {
        let doubled = 1 << before.min(16) as u32;
        self.first.saturating_mul(doubled).min(self.longest)
    }
}

/// What happens as it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A file is being sent.
    Sending(String),
    /// It arrived, and the service is at work on it.
    Sent(String),
    /// It is there, with its id.
    Uploaded(String, u64),
    /// It is over. The last event of [`start`].
    Ended(Result<Summary, String>),
}

/// How each file chosen ended, by its path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub uploaded: BTreeMap<String, u64>,
    /// Those the service is not done with: a later run asks after them.
    pub waiting: BTreeSet<String>,
    /// Those that may be there or may not.
    pub unsure: BTreeSet<String>,
    /// Those Roblox refused, with why.
    pub refused: BTreeMap<String, String>,
    /// Those that could not be sent or asked about this time, with why.
    pub failed: BTreeMap<String, String>,
    /// Those not come to, with what stopped the run.
    pub left: BTreeSet<String>,
    pub stopped: Option<String>,
}

impl Summary {
    /// Whether every file chosen is there.
    pub fn is_whole(&self) -> bool {
        let Summary {
            uploaded: _,
            waiting,
            unsure,
            refused,
            failed,
            left,
            stopped,
        } = self;
        waiting.is_empty()
            && unsure.is_empty()
            && refused.is_empty()
            && failed.is_empty()
            && left.is_empty()
            && stopped.is_none()
    }
}

/// [`run`] on a thread of its own, for a window.
pub fn start(job: Job, service: Arc<dyn Service>, pace: Pace) -> Fetching<Event> {
    Fetching::on_a_thread("uploads", move |stop, say| {
        let ended = run(&job, &*service, pace, stop, say);
        say(Event::Ended(ended));
    })
}

/// Sends the files chosen that are not there, one after another, and waits for what comes
/// of them and of those an earlier run sent. `stop` ends it before the next file, and ends
/// a wait. An error is of the record, which nothing can go on without.
pub fn run(
    job: &Job,
    service: &dyn Service,
    pace: Pace,
    stop: &AtomicBool,
    said: &(dyn Fn(Event) + Sync),
) -> Result<Summary, String> {
    let _guard = Guard::take(&job.lock)?;
    let mut run = Run {
        job,
        service,
        pace,
        stop,
        said,
        lock: Lock::read(&job.lock)?,
        key: 0,
        looked_in: BTreeSet::new(),
        summary: Summary::default(),
    };
    run.all()?;
    Ok(run.summary)
}

struct Run<'a> {
    job: &'a Job,
    service: &'a dyn Service,
    pace: Pace,
    stop: &'a AtomicBool,
    said: &'a (dyn Fn(Event) + Sync),
    lock: Lock,
    /// The key that worked last.
    key: usize,
    /// The models asked for in this run, as each is once.
    looked_in: BTreeSet<u64>,
    summary: Summary,
}

fn owner(to: To) -> OwnerId {
    match to {
        To::User(id) => OwnerId::User(id),
        To::Group(id) => OwnerId::Group(id),
    }
}

/// What a file is called there: its name less its ending, and no longer than the service
/// shows.
fn called(file: &str) -> String {
    let name = file.rsplit('/').next().unwrap_or(file);
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    stem.chars().take(50).collect()
}

/// Whether a refusal is of how much was sent and not of the file, by its words: the
/// documentation gives no code for it.
fn is_of_a_limit(why: &str) -> bool {
    let why = why.to_ascii_lowercase();
    ["quota", "limit", "too many", "exhausted"]
        .iter()
        .any(|word| why.contains(word))
}

impl Run<'_> {
    fn all(&mut self) -> Result<(), String> {
        self.review()?;
        // What an earlier run left is asked after first: it may be all there is to do.
        self.settle(1)?;
        self.take_known()?;
        let mut same_as = Vec::new();
        let items = &self.job.items;
        for (at, item) in items.iter().enumerate() {
            let mut item = item.clone();
            item.look(&self.lock, self.job.to);
            // One whose given id will not do waits for another word of it.
            let is_known = self.job.known.contains_key(&item.file);
            if !self.is_to_send(&item) || (is_known && !self.job.anew.contains(&item.file)) {
                continue;
            }
            if self.stop.load(Ordering::Relaxed) {
                self.summary.stopped = Some("it was stopped".to_owned());
            }
            if self.summary.stopped.is_some() {
                let rest = items[at..].iter().filter(|item| {
                    let mut item = (*item).clone();
                    item.look(&self.lock, self.job.to);
                    self.is_to_send(&item)
                });
                let rest: Vec<_> = rest.map(|item| item.file.clone()).collect();
                self.summary.left.extend(rest);
                break;
            }
            self.summary.failed.remove(&item.file);
            if !self.take_same(&item)? {
                if self.is_on_its_way(&item) {
                    same_as.push(item);
                } else {
                    self.send(&item)?;
                }
            }
        }
        self.settle(self.pace.rounds)?;
        for item in same_as {
            if !self.take_same(&item)? {
                let why = "a file that holds the same is not there yet. Run it again";
                self.summary.failed.insert(item.file, why.to_owned());
            }
        }
        self.sum_up();
        Ok(())
    }

    fn is_to_send(&self, item: &Item) -> bool {
        let asked_for = matches!(
            item.state,
            State::Refused(_) | State::MayHaveArrived | State::Waiting
        );
        item.is_to_send() || (asked_for && item.sends.is_ok() && self.job.anew.contains(&item.file))
    }

    /// Says how each file chosen ended that nothing was said of yet.
    fn sum_up(&mut self) {
        for item in &self.job.items {
            let mut item = item.clone();
            item.look(&self.lock, self.job.to);
            let summary = &mut self.summary;
            if summary.failed.contains_key(&item.file) || summary.left.contains(&item.file) {
                continue;
            }
            match (item.state, item.id) {
                (State::Uploaded { .. }, Some(id)) => {
                    summary.uploaded.insert(item.file, id);
                }
                (State::Waiting, _) => {
                    summary.waiting.insert(item.file);
                }
                (State::MayHaveArrived, _) => {
                    summary.unsure.insert(item.file);
                }
                (State::Refused(why), _) => {
                    summary.refused.insert(item.file, why);
                }
                (State::NotTaken(why), _) => {
                    summary.failed.insert(item.file, why);
                }
                // Another content of it is on its way still.
                _ => {
                    let why = "what it held before is on its way still. Run it again";
                    summary.failed.insert(item.file, why.to_owned());
                }
            }
        }
    }

    /// Changes the record, as it is on the disk now.
    fn change(&mut self, change: impl FnOnce(&mut Lock)) -> Result<(), String> {
        let mut lock = Lock::read(&self.job.lock)?;
        change(&mut lock);
        lock.write(&self.job.lock)?;
        self.lock = lock;
        Ok(())
    }

    /// Waits, unless it is told to stop.
    fn wait(&self, long: Duration) -> bool {
        let end = Instant::now() + long;
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return false;
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return true;
            }
            std::thread::sleep(left.min(Duration::from_millis(50)));
        }
    }

    /// Asks with each key until one may, the one that worked last first. What may pass is
    /// asked again a few times, unless it may have been done.
    fn ask<T>(
        &mut self,
        ask: &dyn Fn(&dyn Service, &ApiKey) -> Result<T, Unsent>,
    ) -> Result<T, Unsent> {
        let keys = &self.job.keys;
        let mut why = Failure::NeedsKey;
        for turn in 0..keys.len() {
            let at = (self.key + turn) % keys.len();
            let mut tries = 0;
            let failed = loop {
                let unsent = match ask(self.service, &keys[at].key) {
                    Ok(answer) => {
                        self.key = at;
                        return Ok(answer);
                    }
                    Err(unsent) if unsent.may_have_arrived => return Err(unsent),
                    Err(unsent) => unsent,
                };
                let wait = match &unsent.why {
                    Failure::RateLimited(asked) => asked.unwrap_or(self.pace.wait(tries + 2)),
                    Failure::Network(_) => self.pace.wait(tries),
                    _ => break unsent.why,
                };
                tries += 1;
                if tries > 3 || wait > self.pace.longest || !self.wait(wait) {
                    return Err(unsent);
                }
            };
            match failed {
                // Another key may do. What says most is told in the end.
                Failure::KeyRefused | Failure::MissingScope | Failure::NotFound => {
                    if matches!(why, Failure::NeedsKey | Failure::KeyRefused) {
                        why = failed;
                    }
                }
                Failure::NotPermitted(_) => why = failed,
                _ => {
                    why = failed;
                    break;
                }
            }
        }
        Err(Unsent {
            why,
            may_have_arrived: false,
        })
    }

    fn get<T>(
        &mut self,
        get: impl Fn(&dyn Service, &ApiKey) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let ask = |service: &dyn Service, key: &ApiKey| {
            get(service, key).map_err(|why| Unsent {
                why,
                may_have_arrived: false,
            })
        };
        self.ask(&ask).map_err(|unsent| unsent.why)
    }

    /// Asks after what Roblox was still looking at. One it has since rejected is refused,
    /// and its id is of no more use.
    fn review(&mut self) -> Result<(), String> {
        let to = self.job.to;
        let reviewed = self.lock.uploaded.iter();
        let reviewed = reviewed.filter(|one| one.reviewing && one.sent.to == to);
        let reviewed: Vec<_> = reviewed.cloned().collect();
        for one in reviewed {
            let id = one.model.unwrap_or(one.id);
            let Ok(review) = self.get(|service, key| service.review(id, key)) else {
                // It is asked again the next time, and nothing waits for it.
                return Ok(());
            };
            if review == Review::Reviewing {
                continue;
            }
            self.change(|lock| {
                let same = |there: &&mut placewright_native::asset_lock::Uploaded| {
                    there.sent.file == one.sent.file && there.sent.to == to && there.id == one.id
                };
                if let Some(there) = lock.uploaded.iter_mut().find(same) {
                    there.reviewing = false;
                }
                // A file on its way since is another content, and is not to be forgotten.
                let free = lock.attempt(&one.sent.file, to).is_none();
                if review == Review::Rejected && free {
                    lock.attempted(one.sent.clone(), Stage::Refused(REJECTED.to_owned()));
                }
            })?;
        }
        Ok(())
    }

    /// Asks after every file on its way, up to so many times.
    fn settle(&mut self, rounds: usize) -> Result<(), String> {
        for round in 0..rounds {
            let to = self.job.to;
            let on_the_way = self.lock.attempts.iter().filter(|one| one.sent.to == to);
            let on_the_way: Vec<_> = on_the_way
                .filter(|one| match &one.stage {
                    Stage::Waiting(_) => !self.summary.failed.contains_key(&one.sent.file),
                    Stage::Arrived(model) => !self.looked_in.contains(model),
                    Stage::Sending | Stage::Refused(_) => false,
                })
                .cloned()
                .collect();
            if on_the_way.is_empty() || (round > 0 && !self.wait(self.pace.wait(round - 1))) {
                return Ok(());
            }
            for one in on_the_way {
                match one.stage {
                    Stage::Waiting(operation) => self.ask_after(one.sent, &operation)?,
                    Stage::Arrived(model) => self.look_in(one.sent, model, true)?,
                    Stage::Sending | Stage::Refused(_) => {}
                }
            }
        }
        Ok(())
    }

    fn ask_after(&mut self, sent: Sent, operation: &str) -> Result<(), String> {
        match self.get(|service, key| service.outcome(operation, key)) {
            Ok(Outcome::Waiting) => Ok(()),
            Ok(Outcome::Refused(why)) => self.refuse(sent, why),
            Ok(Outcome::Made {
                review: Review::Rejected,
                ..
            }) => self.refuse(sent, REJECTED.to_owned()),
            Ok(Outcome::Made { id, review }) => {
                let reviewing = review == Review::Reviewing;
                if sent.kind == placewright_download::UploadKind::Model.name() {
                    self.change(|lock| lock.attempted(sent.clone(), Stage::Arrived(id)))?;
                    self.look_in(sent, id, reviewing)
                } else {
                    self.there(sent, id, None, reviewing)
                }
            }
            Err(why) => {
                let why = format!(
                    "it was sent, and what came of it cannot be asked: {}",
                    OfUpload(&why)
                );
                self.summary.failed.insert(sent.file, why);
                Ok(())
            }
        }
    }

    fn there(
        &mut self,
        sent: Sent,
        id: u64,
        model: Option<u64>,
        reviewing: bool,
    ) -> Result<(), String> {
        let file = sent.file.clone();
        self.change(|lock| lock.arrived(sent, id, model, reviewing))?;
        (self.said)(Event::Uploaded(file, id));
        Ok(())
    }

    fn refuse(&mut self, sent: Sent, why: String) -> Result<(), String> {
        self.change(|lock| lock.attempted(sent, Stage::Refused(why)))
    }

    /// Reads the id of the mesh in the model that a file became.
    fn look_in(&mut self, sent: Sent, model: u64, reviewing: bool) -> Result<(), String> {
        self.looked_in.insert(model);
        let why = match self.get(|service, key| service.download(model, key)) {
            Ok(bytes) => {
                return match mesh::in_model(&bytes) {
                    Ok(id) => self.there(sent, id, Some(model), reviewing),
                    Err(why) => self.refuse(sent, why),
                }
            }
            Err(Failure::MissingScope | Failure::NotPermitted(_)) => {
                format!("no API key may: one needs the scope {SCOPE} too")
            }
            Err(why) => OfUpload(&why).to_string(),
        };
        let why = format!(
            "it is there as the model {model}, and the id of its mesh cannot be read: {why}. Run \
             it again, and it is not sent again"
        );
        self.summary.failed.insert(sent.file, why);
        Ok(())
    }

    /// Notes the files whose ids the developer gave.
    fn take_known(&mut self) -> Result<(), String> {
        let job = self.job;
        for (file, id) in &job.known {
            let (id, to) = (*id, job.to);
            let item = job.items.iter().find(|item| item.file == *file);
            let sends = item.and_then(|item| item.sends.as_ref().ok());
            let Some(sends) = sends else {
                let why = "it is not a file that can be uploaded".to_owned();
                self.summary.failed.insert(file.clone(), why);
                continue;
            };
            let sent = sends.record(file, to);
            let whose = self.get(|service, key| service.owner(id, key));
            let why = match whose {
                Ok(Some(whose)) if whose == owner(to) => {
                    if sends.is_mesh() {
                        self.change(|lock| lock.attempted(sent.clone(), Stage::Arrived(id)))?;
                        self.look_in(sent, id, true)?;
                    } else {
                        self.there(sent, id, None, true)?;
                    }
                    continue;
                }
                Ok(_) => format!("asset {id} is not one of {to}'s"),
                Err(why) => format!("asset {id} cannot be looked at: {}", OfUpload(&why)),
            };
            self.summary.failed.insert(file.clone(), why);
        }
        Ok(())
    }

    /// Gives a file the id of another that holds the same and is there, if there is one.
    fn take_same(&mut self, item: &Item) -> Result<bool, String> {
        let Ok(sends) = &item.sends else {
            return Ok(false);
        };
        let sent = sends.record(&item.file, self.job.to);
        let refused = |file: &str| {
            let attempt = self.lock.attempt(file, sent.to);
            attempt.is_some_and(|one| matches!(one.stage, Stage::Refused(_)))
        };
        let same = self.lock.uploaded.iter().find(|one| {
            one.sent.file != sent.file && is_same(&one.sent, &sent) && !refused(&one.sent.file)
        });
        let Some(same) = same.cloned() else {
            return Ok(false);
        };
        self.there(sent, same.id, same.model, same.reviewing)?;
        Ok(true)
    }

    /// Whether another file that holds the same is on its way.
    fn is_on_its_way(&self, item: &Item) -> bool {
        let Ok(sends) = &item.sends else {
            return false;
        };
        let sent = sends.record(&item.file, self.job.to);
        self.lock.attempts.iter().any(|one| {
            one.sent.file != sent.file
                && is_same(&one.sent, &sent)
                && !matches!(one.stage, Stage::Refused(_))
        })
    }

    fn send(&mut self, item: &Item) -> Result<(), String> {
        let Ok(sends) = &item.sends else {
            return Ok(());
        };
        let file = &item.file;
        let read = placewright_native::files::read(&sends.path).and_then(|bytes| {
            let sum = Sha256::digest(&bytes);
            let sum: String = sum.iter().map(|byte| format!("{byte:02x}")).collect();
            if sum != sends.sha256 {
                return Err("it was changed meanwhile. Run it again".to_owned());
            }
            if !sends.converted {
                return Ok(bytes);
            }
            let (_, made) = placewright_place::supply(&bytes)?;
            if made.len() as u64 > LARGEST {
                return Err("as a PNG it is more than the 20 MB that Roblox takes".to_owned());
            }
            Ok(made.into_owned())
        });
        let bytes = match read {
            Ok(bytes) if !self.job.keys.is_empty() => bytes,
            Ok(_) => {
                self.summary.stopped = Some(OfUpload(&Failure::NeedsKey).to_string());
                self.summary.left.insert(file.clone());
                return Ok(());
            }
            Err(why) => {
                self.summary.failed.insert(file.clone(), why);
                return Ok(());
            }
        };
        let sent = sends.record(file, self.job.to);
        self.change(|lock| lock.attempted(sent.clone(), Stage::Sending))?;
        (self.said)(Event::Sending(file.clone()));
        let (name, over) = (called(file), sends.over);
        let parcel = Parcel {
            kind: sends.kind,
            name: &name,
            to: owner(self.job.to),
            content_type: sends.content_type,
            bytes: &bytes,
        };
        let unsent = match self.ask(&|service, key| service.send(&parcel, over, key)) {
            Ok(operation) => {
                let noted = Stage::Waiting(operation.clone());
                self.change(|lock| lock.attempted(sent, noted))
                    .map_err(|why| {
                        format!("{why}. `{file}` was sent, as the operation {operation}")
                    })?;
                (self.said)(Event::Sent(file.clone()));
                return Ok(());
            }
            Err(unsent) => unsent,
        };
        let why = OfUpload(&unsent.why).to_string();
        if unsent.may_have_arrived {
            // The record says it was being sent. The next may fare no better, and then it
            // would be unsure of that too.
            self.summary.stopped = Some(format!("`{file}` may have arrived or not: {why}"));
            return Ok(());
        }
        match &unsent.why {
            Failure::Refused(said) if !is_of_a_limit(said) => self.refuse(sent, said.clone()),
            Failure::Moderated => self.refuse(sent, why),
            // Any other would be met by the next file as well.
            _ => {
                self.change(|lock| lock.forget_attempt(&sent.file, sent.to))?;
                self.summary.left.insert(file.clone());
                self.summary.stopped = Some(why);
                Ok(())
            }
        }
    }
}

const REJECTED: &str = "Roblox's moderation rejected it";

/// Whether two files become the same asset.
fn is_same(one: &Sent, other: &Sent) -> bool {
    one.to == other.to && one.kind == other.kind && one.sha256 == other.sha256
}
