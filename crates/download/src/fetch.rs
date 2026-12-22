//! Fetching a project's assets: from the cache, then from the downloader, a few at a
//! time, waiting where it is told to and trying again what may pass.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use placewright_packager::assets::{self, FileType, Files, Seen};

use crate::owners::Keys;
use crate::{Cache, Downloader, Failure, NamedKey};

/// How many assets are asked for at once.
pub const AT_ONCE: usize = 4;

/// How many assets in a row may fail by the connection before the rest are given up.
const LOST: usize = 3;

/// What to fetch, and where to.
#[derive(Clone, Debug)]
pub struct Job {
    pub ids: Vec<u64>,
    /// The project's assets folder. An id it already has a file for is left alone.
    pub folder: PathBuf,
    pub cache: Cache,
    /// The keys to ask with, in the order to try them.
    pub keys: Vec<NamedKey>,
    /// Whether to ask for each anew, whatever the project and the cache hold.
    pub again: bool,
}

/// How long to wait before trying again.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    /// Before the second, third and fourth tries, when no wait is asked for.
    pub delays: [Duration; 3],
    /// The longest wait asked for that is waited out; a longer one ends the run.
    pub longest: Duration,
}

impl Default for Pace {
    fn default() -> Pace {
        Pace {
            delays: [1, 3, 9].map(Duration::from_secs),
            longest: Duration::from_secs(60),
        }
    }
}

/// What happened, as it happens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The asset is being asked for.
    Started(u64),
    /// The asset is in the project, from the cache.
    Cached(u64),
    /// The asset is in the project and the cache, downloaded.
    Downloaded(u64),
    Failed(u64, Failure),
    /// The key of this name was refused outright, and is asked with no more.
    KeyRefused(String),
}

/// What the threads of one run share.
struct Shared<'a> {
    job: &'a Job,
    keys: Keys<'a>,
    pace: Pace,
    stop: &'a AtomicBool,
    say: &'a (dyn Fn(Event) + Sync),
    queue: Mutex<VecDeque<u64>>,
    /// When the next request may go, once one was told to wait.
    not_before: Mutex<Instant>,
    /// Why the rest are given up, once they are.
    halted: Mutex<Option<Failure>>,
    /// How many in a row failed by the connection.
    lost: Mutex<usize>,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Fetches each asset of a job, saying what happens, and returns when all are done or
/// `stop` is set. Each asset ends in one event after `Started`, save those a stop leaves.
pub fn fetch(
    job: &Job,
    downloader: &dyn Downloader,
    pace: Pace,
    stop: &AtomicBool,
    say: &(dyn Fn(Event) + Sync),
) {
    let had = if job.again {
        Files::default()
    } else {
        Files::read(&job.folder, &mut Seen::default()).unwrap_or_default()
    };
    let mut queue = VecDeque::new();
    for &id in &job.ids {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        if had.by_id.contains_key(&id) || queue.contains(&id) {
            continue;
        }
        match (!job.again).then(|| job.cache.get(id)).flatten() {
            Some(bytes) => match assets::store(&job.folder, id, &bytes, None) {
                Ok(_) => say(Event::Cached(id)),
                Err(why) => say(Event::Failed(id, Failure::Disk(why))),
            },
            None => queue.push_back(id),
        }
    }
    let threads = queue.len().min(AT_ONCE);
    let refused = |name: &str| say(Event::KeyRefused(name.to_owned()));
    let shared = Shared {
        job,
        keys: Keys::new(&job.keys, downloader, &refused),
        pace,
        stop,
        say,
        queue: Mutex::new(queue),
        not_before: Mutex::new(Instant::now()),
        halted: Mutex::new(None),
        lost: Mutex::new(0),
    };
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| shared.work());
        }
    });
}

impl Shared<'_> {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn work(&self) {
        while !self.stopped() {
            let Some(id) = lock(&self.queue).pop_front() else {
                return;
            };
            let halted = lock(&self.halted).clone();
            let result = match halted {
                Some(why) => Err(why),
                None => {
                    (self.say)(Event::Started(id));
                    match self.one(id) {
                        Some(result) => result,
                        None => return,
                    }
                }
            };
            (self.say)(match result {
                Ok(()) => Event::Downloaded(id),
                Err(why) => Event::Failed(id, why),
            });
        }
    }

    /// Fetches one asset, trying again what may pass; `None` when stopped.
    fn one(&self, id: u64) -> Option<Result<(), Failure>> {
        let mut delays = self.pace.delays.into_iter();
        let mut tried = HashMap::new();
        let failure = loop {
            if !self.wait() {
                return None;
            }
            let failure = match self.keys.download(id, &mut tried) {
                Ok(bytes) => match self.keep(id, &bytes) {
                    Ok(()) => {
                        *lock(&self.lost) = 0;
                        return Some(Ok(()));
                    }
                    Err(failure) => failure,
                },
                Err(failure) => failure,
            };
            if !failure.passes() {
                break failure;
            }
            let Some(delay) = delays.next() else {
                break failure;
            };
            let delay = match &failure {
                Failure::RateLimited(Some(asked)) if *asked > self.pace.longest => break failure,
                Failure::RateLimited(Some(asked)) => *asked,
                _ => delay,
            };
            let until = Instant::now() + delay;
            if let Failure::RateLimited(_) = failure {
                // Every request waits, not this one alone.
                let mut not_before = lock(&self.not_before);
                *not_before = until.max(*not_before);
            } else if !self.wait_until(until) {
                return None;
            }
        };
        let ends_run = match &failure {
            Failure::NeedsKey
            | Failure::KeyRefused
            | Failure::MissingScope
            | Failure::RateLimited(_)
            | Failure::Disk(_) => true,
            Failure::Network(_) => {
                let mut lost = lock(&self.lost);
                *lost += 1;
                *lost >= LOST
            }
            _ => {
                *lock(&self.lost) = 0;
                false
            }
        };
        if ends_run {
            lock(&self.halted).get_or_insert(failure.clone());
        }
        Some(Err(failure))
    }

    /// Keeps what came in the cache, then in the project.
    fn keep(&self, id: u64, bytes: &[u8]) -> Result<(), Failure> {
        if bytes.is_empty() || FileType::of(bytes) == FileType::Page {
            return Err(Failure::Refused("what came is not an asset".to_owned()));
        }
        self.job.cache.put(id, bytes).map_err(Failure::Disk)?;
        assets::store(&self.job.folder, id, bytes, None).map_err(Failure::Disk)?;
        Ok(())
    }

    /// Waits until requests may go. False when stopped first.
    fn wait(&self) -> bool {
        loop {
            let until = *lock(&self.not_before);
            if until <= Instant::now() {
                return !self.stopped();
            }
            if !self.wait_until(until) {
                return false;
            }
        }
    }

    fn wait_until(&self, until: Instant) -> bool {
        while !self.stopped() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return true;
            }
            std::thread::sleep(left.min(Duration::from_millis(50)));
        }
        false
    }
}

/// A job running on a thread of its own. Dropping it stops it.
pub struct Fetching {
    events: Receiver<Event>,
    stop: Arc<AtomicBool>,
}

impl Fetching {
    pub fn start(job: Job, downloader: Arc<dyn Downloader>, pace: Pace) -> Fetching {
        let (send, events) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        std::thread::Builder::new()
            .name("assets".to_owned())
            .spawn(move || {
                fetch(&job, &*downloader, pace, &stopped, &|event| {
                    let _ = send.send(event);
                });
            })
            .expect("a thread can be started");
        Fetching { events, stop }
    }

    /// Asks it to stop: what is being asked for now is finished, and no more is begun.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// What has happened since the last call, and whether it is over.
    pub fn poll(&mut self) -> (Vec<Event>, bool) {
        let mut events = Vec::new();
        loop {
            match self.events.try_recv() {
                Ok(event) => events.push(event),
                Err(TryRecvError::Empty) => return (events, false),
                Err(TryRecvError::Disconnected) => return (events, true),
            }
        }
    }
}

impl Drop for Fetching {
    fn drop(&mut self) {
        self.stop();
    }
}
