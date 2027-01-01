//! The loader: asks for assets by content id and hands them over as they arrive,
//! from a pack on disk or over HTTP alike.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::rc::Rc;

use crate::bundle::{Trailer, TRAILER_LEN};
use crate::fetch::{cut, Came, Fetch, FetchError, Reply, Span, Unsound};
use crate::fetches::Fetches;
use crate::hash::Hash;
use crate::ids::Form;
use crate::index::{Index, IndexError, Piece, Side};
use crate::{piece_path, INDEX_PATH};

/// How long one try at a fetch may take, in seconds, before it is given up and tried
/// again.
pub const ATTEMPT_TIMEOUT: f64 = 30.0;

/// How long a small piece may take, in seconds, before it is asked for once more while the
/// first fetch goes on: one can hang where the next would not.
pub const HURRY: f64 = 4.0;

/// The largest piece that is hurried, in bytes.
const SMALL: u64 = 64 * 1024;

/// How many times a fetch is tried before its asset fails.
pub const MAX_ATTEMPTS: u32 = 4;

/// How long to wait before the second, third and fourth tries, in seconds.
pub const RETRY_DELAYS: [f64; 3] = [1.0, 3.0, 9.0];

/// How many fetches run at once: what a browser allows to one host over HTTP/1.1.
pub const MAX_IN_FLIGHT: usize = 6;

/// How often one poll goes round, so that answers that come at once are handed over
/// in the same poll.
const ROUNDS: usize = 64;

/// Where a pack is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    /// A folder, as a URL or a path: the index at `<folder>/index`, each piece at
    /// `<folder>/pieces/<hash>`.
    Folder(String),
    /// One file, as a URL or a path; see [`bundle`](crate::bundle).
    Bundle(String),
}

/// Why an asset cannot be had. `tries` is how many times it was fetched.
#[derive(Clone, Debug, PartialEq)]
pub enum LoadError {
    /// The pack has no asset by that id.
    Unknown,
    /// A file of the pack is not there.
    Missing { location: String },
    /// Fewer bytes came than the pack says the piece holds.
    Truncated {
        location: String,
        expected: u64,
        got: u64,
        tries: u32,
    },
    /// What came is not what the pack says: its hash differs, or it does not decode.
    Corrupt {
        location: String,
        why: String,
        tries: u32,
    },
    /// Nothing came in time.
    TimedOut { location: String, tries: u32 },
    /// The fetch failed.
    Failed {
        location: String,
        why: String,
        tries: u32,
    },
    /// The index cannot be read.
    Index(IndexError),
    /// The pack was made for another build.
    WrongBuild { pack: String, ours: String },
    /// The pack is not for this side.
    WrongSide(Side),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let times = |tries: &u32| match tries {
            1 => "once".to_owned(),
            n => format!("{n} times"),
        };
        match self {
            LoadError::Unknown => write!(f, "the game's files hold no such asset"),
            LoadError::Missing { location } => {
                write!(f, "`{location}` is missing from the game's files")
            }
            LoadError::Truncated {
                location,
                expected,
                got,
                tries,
            } => write!(
                f,
                "`{location}` was cut short: {got} of {expected} bytes came (tried {})",
                times(tries)
            ),
            LoadError::Corrupt {
                location,
                why,
                tries,
            } => write!(f, "`{location}` is damaged: {why} (tried {})", times(tries)),
            LoadError::TimedOut { location, tries } => write!(
                f,
                "`{location}` did not come within {ATTEMPT_TIMEOUT} seconds (tried {})",
                times(tries)
            ),
            LoadError::Failed {
                location,
                why,
                tries,
            } => write!(
                f,
                "cannot fetch `{location}`: {why} (tried {})",
                times(tries)
            ),
            LoadError::Index(error) => write!(f, "{error}"),
            LoadError::WrongBuild { pack, ours } => write!(
                f,
                "the game's files are from a different version (they are build {pack}, this \
                 copy is build {ours}). Get the current version of the game and try again"
            ),
            LoadError::WrongSide(side) => write!(
                f,
                "these are not the files a {} needs",
                match side {
                    Side::Client => "client",
                    Side::Server => "server",
                }
            ),
        }
    }
}

impl std::error::Error for LoadError {}

/// An asset asked for, or why it cannot be had.
#[derive(Clone, Debug, PartialEq)]
pub struct Loaded {
    /// The id it was asked for by.
    pub id: String,
    /// Its bytes, decoded.
    pub result: Result<Vec<u8>, LoadError>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    /// A bundle's trailer.
    Trailer,
    /// The index, and where it is in a bundle.
    Index(Option<Span>),
    Piece(Hash),
}

#[derive(Debug)]
enum State {
    /// To be started at the next chance.
    Ready,
    Flying {
        reply: Reply,
        since: f64,
        /// The second fetch of the same try, and whether there was one.
        again: Option<Reply>,
        hurried: bool,
    },
    /// Waiting to be tried again.
    Resting { until: f64 },
}

#[derive(Debug)]
struct Job {
    target: Target,
    tries: u32,
    state: State,
}

/// Whether a failed try is worth another.
enum Outcome {
    Done,
    Retry(LoadError),
    Fail(LoadError),
}

#[derive(Debug)]
enum IndexState {
    Waiting,
    Ready(Rc<Index>),
    Failed(LoadError),
}

/// Reads one pack. Nothing it does waits: [`request`](Self::request) notes what is
/// wanted, and each [`poll`](Self::poll) starts fetches, takes the answers that have
/// come, and hands over every asset that is done.
///
/// The index is fetched first. A piece's bytes are checked against the index's size
/// and hash before they are handed over. A fetch that fails, comes short, comes
/// damaged or takes longer than [`ATTEMPT_TIMEOUT`] is tried again after
/// [`RETRY_DELAYS`], [`MAX_ATTEMPTS`] times in all; a file that is not there, an index
/// of another version and a pack of another build are not.
pub struct Loader {
    fetch: Box<dyn Fetch>,
    location: Location,
    build: Option<String>,
    side: Option<Side>,
    index: IndexState,
    jobs: Vec<Job>,
    /// The ids asked for and not yet handed over.
    asked: BTreeSet<String>,
    /// For each piece being fetched, the ids waiting for it.
    waiting: BTreeMap<Hash, Vec<String>>,
    done: Vec<Loaded>,
    fetches: Fetches,
}

impl Loader {
    /// A loader for the pack at `location`, which starts by fetching its index.
    pub fn new(fetch: Box<dyn Fetch>, location: Location) -> Loader {
        let first = match location {
            Location::Folder(_) => Target::Index(None),
            Location::Bundle(_) => Target::Trailer,
        };
        Loader {
            fetch,
            location,
            build: None,
            side: None,
            index: IndexState::Waiting,
            jobs: vec![Job {
                target: first,
                tries: 0,
                state: State::Ready,
            }],
            asked: BTreeSet::new(),
            waiting: BTreeMap::new(),
            done: Vec::new(),
            fetches: Fetches::default(),
        }
    }

    /// Tells `fetches`, which other loaders of the game tell too, what is asked for and
    /// what becomes of it, and gives what it holds without fetching it. The index of the
    /// pack is read by the first of them that needs it, for them all.
    pub fn report_to(mut self, fetches: &Fetches) -> Loader {
        self.fetches = fetches.clone();
        self
    }

    /// Refuses a pack made for another build: one that is neither `build` nor a
    /// game's build of it (see [`build_fits`](crate::build_fits)).
    pub fn expect_build(mut self, build: &str) -> Loader {
        self.build = Some(build.to_owned());
        self
    }

    /// Refuses a pack that is not for this side.
    pub fn expect_side(mut self, side: Side) -> Loader {
        self.side = Some(side);
        self
    }

    /// The index, once it has come.
    pub fn index(&self) -> Option<&Index> {
        match &self.index {
            IndexState::Ready(index) => Some(index),
            _ => None,
        }
    }

    /// Why the index cannot be had, if it cannot. Every asset then fails with it.
    pub fn failure(&self) -> Option<&LoadError> {
        match &self.index {
            IndexState::Failed(error) => Some(error),
            _ => None,
        }
    }

    /// How many assets are asked for and not yet handed over.
    pub fn pending(&self) -> usize {
        self.asked.len()
    }

    /// Asks for the asset a content id or a reference names. It is handed over by a
    /// later poll, once, however many times it is asked for meanwhile. An id with the
    /// suffix of a [`Form`] names what the packager made of the asset, or the asset
    /// itself in a pack that has none; the bytes tell which.
    pub fn request(&mut self, id: &str) {
        if !self.asked.insert(id.to_owned()) {
            return;
        }
        self.fetches.begun(Form::split(id).0);
        if let Some(bytes) = self.fetches.take(id, self.index()) {
            return self.finish(id.to_owned(), Ok(bytes));
        }
        match &self.index {
            IndexState::Waiting => {}
            IndexState::Ready(_) => self.route(id.to_owned()),
            IndexState::Failed(error) => {
                let error = error.clone();
                self.finish(id.to_owned(), Err(error));
            }
        }
    }

    /// Starts what can start, takes what has come and hands over what is done. `now`
    /// is the host's clock in seconds; it only has to count up.
    pub fn poll(&mut self, now: f64) -> Vec<Loaded> {
        for _ in 0..ROUNDS {
            if !self.round(now) {
                break;
            }
        }
        std::mem::take(&mut self.done)
    }

    /// One round of polling. Says whether anything happened.
    fn round(&mut self, now: f64) -> bool {
        let mut moved = self.share_index();
        let mut jobs = std::mem::take(&mut self.jobs);
        let mut kept = Vec::new();
        for mut job in jobs.drain(..) {
            let answer = match &mut job.state {
                State::Flying {
                    reply,
                    since,
                    again,
                    ..
                } => match first_of(reply, again) {
                    Some(answer) => Some(match answer {
                        Came::Answer(answer) => answer.map(Ok).map_err(|error| (error, false)),
                        Came::Piece(piece) => Ok(Err(piece)),
                    }),
                    None if now - *since > ATTEMPT_TIMEOUT => {
                        Some(Err((FetchError::Failed(String::new()), true)))
                    }
                    None => None,
                },
                State::Resting { until } if now >= *until => {
                    job.state = State::Ready;
                    None
                }
                _ => None,
            };
            let Some(answer) = answer else {
                kept.push(job);
                continue;
            };
            moved = true;
            job.tries += 1;
            let location = self.location_of(job.target).0;
            let outcome = match answer {
                Ok(Ok(bytes)) => self.take(job.target, bytes, job.tries),
                Ok(Err(came)) => match job.target {
                    Target::Piece(hash) => self.take_piece(hash, location, came, job.tries),
                    _ => Outcome::Done,
                },
                Err((_, true)) => Outcome::Retry(LoadError::TimedOut {
                    location,
                    tries: job.tries,
                }),
                Err((FetchError::NotFound, _)) => Outcome::Fail(LoadError::Missing { location }),
                Err((FetchError::Status(status), _)) => {
                    let error = LoadError::Failed {
                        location,
                        why: format!("the host answered {status}"),
                        tries: job.tries,
                    };
                    if status >= 500 || status == 408 || status == 429 {
                        Outcome::Retry(error)
                    } else {
                        Outcome::Fail(error)
                    }
                }
                Err((FetchError::Truncated { expected, got }, _)) => {
                    Outcome::Retry(LoadError::Truncated {
                        location,
                        expected,
                        got,
                        tries: job.tries,
                    })
                }
                Err((FetchError::Failed(why), _)) => Outcome::Retry(LoadError::Failed {
                    location,
                    why,
                    tries: job.tries,
                }),
            };
            match outcome {
                Outcome::Done => {}
                Outcome::Retry(_) if job.tries < MAX_ATTEMPTS => {
                    let delay = RETRY_DELAYS[(job.tries as usize - 1).min(RETRY_DELAYS.len() - 1)];
                    job.state = State::Resting { until: now + delay };
                    kept.push(job);
                }
                Outcome::Retry(error) | Outcome::Fail(error) => self.fail(job.target, error),
            }
        }
        // Jobs added while answers were taken, such as the index's after the trailer.
        kept.append(&mut self.jobs);
        let mut flying = kept
            .iter()
            .filter(|job| matches!(job.state, State::Flying { .. }))
            .count();
        for job in &mut kept {
            let small = self
                .piece_at(job.target)
                .is_some_and(|piece| piece.stored_size <= SMALL);
            let State::Flying {
                since,
                again,
                hurried,
                ..
            } = &mut job.state
            else {
                continue;
            };
            if small && !*hurried && now - *since > HURRY {
                *hurried = true;
                let (location, span) = self.location_of(job.target);
                let reply = self.reply_for(job.target);
                self.fetch.fetch_again(&location, span, reply.clone());
                *again = Some(reply);
                moved = true;
            }
        }
        for job in &mut kept {
            if flying >= MAX_IN_FLIGHT {
                break;
            }
            if matches!(job.state, State::Ready) {
                let (location, span) = self.location_of(job.target);
                let reply = self.reply_for(job.target);
                if job.tries == 0 {
                    self.fetch.fetch(&location, span, reply.clone());
                } else {
                    self.fetch.fetch_again(&location, span, reply.clone());
                }
                job.state = State::Flying {
                    reply,
                    since: now,
                    again: None,
                    hurried: false,
                };
                flying += 1;
                moved = true;
            }
        }
        self.jobs = kept;
        moved
    }

    /// Where a target is fetched from.
    fn location_of(&self, target: Target) -> (String, Option<Span>) {
        match (&self.location, target) {
            (Location::Folder(base), Target::Piece(hash)) => (join(base, &piece_path(&hash)), None),
            (Location::Folder(base), _) => (join(base, INDEX_PATH), None),
            (Location::Bundle(file), Target::Trailer) => {
                (file.clone(), Some(Span::Last { len: TRAILER_LEN }))
            }
            (Location::Bundle(file), Target::Index(span)) => (file.clone(), span),
            (Location::Bundle(file), Target::Piece(hash)) => {
                let span = self.piece(hash).map(|piece| Span::At {
                    start: piece.offset.unwrap_or_default(),
                    len: piece.stored_size,
                });
                (file.clone(), span)
            }
        }
    }

    /// Where the answer for a target is to go.
    fn reply_for(&self, target: Target) -> Reply {
        let piece = self.piece_at(target).cloned();
        piece.map_or_else(Reply::new, Reply::for_piece)
    }

    /// The piece a target is, if it is one.
    fn piece_at(&self, target: Target) -> Option<&Piece> {
        match target {
            Target::Piece(hash) => self.piece(hash),
            _ => None,
        }
    }

    fn piece(&self, hash: Hash) -> Option<&Piece> {
        self.index().and_then(|index| index.pieces.get(&hash))
    }

    /// Takes what came for a target.
    fn take(&mut self, target: Target, bytes: Vec<u8>, tries: u32) -> Outcome {
        let (location, span) = self.location_of(target);
        let bytes = cut(bytes, span);
        match target {
            Target::Trailer => match Trailer::read(&bytes) {
                Some(trailer) => {
                    if let Err(error) = IndexError::of_version(u32::from(trailer.version)) {
                        return Outcome::Fail(LoadError::Index(error));
                    }
                    self.jobs.push(Job {
                        target: Target::Index(Some(Span::At {
                            start: trailer.index_offset,
                            len: trailer.index_len,
                        })),
                        tries: 0,
                        state: State::Ready,
                    });
                    Outcome::Done
                }
                None => Outcome::Fail(LoadError::Index(IndexError::Damaged(format!(
                    "`{location}` does not end as a PlaceWright pack"
                )))),
            },
            Target::Index(_) => match Index::parse(&bytes) {
                Ok(index) => {
                    let index = Rc::new(index);
                    self.fetches.keep_index(&self.location, &index);
                    match self.take_index(index) {
                        Ok(()) => Outcome::Done,
                        Err(error) => Outcome::Fail(error),
                    }
                }
                Err(IndexError::Damaged(why)) => Outcome::Retry(LoadError::Corrupt {
                    location,
                    why,
                    tries,
                }),
                Err(error) => Outcome::Fail(LoadError::Index(error)),
            },
            // Its reply checks it, and gives it to `take_piece`.
            Target::Piece(_) => Outcome::Done,
        }
    }

    /// Takes the index another loader of the game has read, if this one is still to.
    fn share_index(&mut self) -> bool {
        if !matches!(self.index, IndexState::Waiting) {
            return false;
        }
        let Some(index) = self.fetches.index_of(&self.location) else {
            return false;
        };
        // Until its index is here it fetches nothing else.
        self.jobs.clear();
        if let Err(error) = self.take_index(index) {
            self.fail(Target::Index(None), error);
        }
        true
    }

    /// Takes the pack's index, unless the pack is not for this build or this side, and
    /// sends what was asked for on its way.
    fn take_index(&mut self, index: Rc<Index>) -> Result<(), LoadError> {
        let ours = self.build.as_ref();
        if let Some(ours) = ours.filter(|ours| !crate::build_fits(&index.build, ours)) {
            return Err(LoadError::WrongBuild {
                pack: index.build.clone(),
                ours: ours.clone(),
            });
        }
        if let Some(side) = self.side.filter(|side| !index.sides.has(*side)) {
            return Err(LoadError::WrongSide(side));
        }
        self.index = IndexState::Ready(index);
        for id in self.asked.clone() {
            self.route(id);
        }
        Ok(())
    }

    /// Hands a piece that came to all that wait for it.
    fn take_piece(
        &mut self,
        hash: Hash,
        location: String,
        came: Result<Vec<u8>, Unsound>,
        tries: u32,
    ) -> Outcome {
        match came {
            Ok(bytes) => {
                let mut ids = self.waiting.remove(&hash).unwrap_or_default();
                let last = ids.pop();
                for id in ids {
                    self.finish(id, Ok(bytes.clone()));
                }
                if let Some(id) = last {
                    self.finish(id, Ok(bytes));
                }
                Outcome::Done
            }
            Err(Unsound::Short { got }) => Outcome::Retry(LoadError::Truncated {
                location,
                expected: self.piece(hash).map_or(0, |piece| piece.stored_size),
                got,
                tries,
            }),
            Err(Unsound::Damaged(why)) => Outcome::Retry(LoadError::Corrupt {
                location,
                why,
                tries,
            }),
        }
    }

    /// A target cannot be had: everything waiting on it fails.
    fn fail(&mut self, target: Target, error: LoadError) {
        match target {
            Target::Piece(hash) => {
                for id in self.waiting.remove(&hash).unwrap_or_default() {
                    self.finish(id, Err(error.clone()));
                }
            }
            Target::Trailer | Target::Index(_) => {
                self.index = IndexState::Failed(error.clone());
                for id in self.asked.clone() {
                    self.finish(id, Err(error.clone()));
                }
            }
        }
    }

    /// Sends an asked id to the piece that holds it, once the index is here.
    fn route(&mut self, id: String) {
        let Some(hash) = self
            .index()
            .and_then(|index| index.resolve(&id))
            .map(|(_, asset)| asset.piece)
        else {
            self.finish(id, Err(LoadError::Unknown));
            return;
        };
        let ids = self.waiting.entry(hash).or_default();
        if ids.contains(&id) {
            return;
        }
        let new = ids.is_empty();
        ids.push(id);
        if new {
            self.jobs.push(Job {
                target: Target::Piece(hash),
                tries: 0,
                state: State::Ready,
            });
        }
    }

    fn finish(&mut self, id: String, result: Result<Vec<u8>, LoadError>) {
        self.asked.remove(&id);
        self.fetches.ended(Form::split(&id).0, result.is_ok());
        self.done.push(Loaded { id, result });
    }
}

/// What came of a fetch that may have been made twice: what is good, or what went wrong
/// once neither is still to come.
fn first_of(reply: &mut Reply, again: &mut Option<Reply>) -> Option<Came> {
    let good = |came: &Came| matches!(came, Came::Answer(Ok(_)) | Came::Piece(Ok(_)));
    let came = reply.take();
    let Some(second) = again else {
        return came;
    };
    match came {
        Some(came) if good(&came) => Some(came),
        // The first failed: the second is all there is to wait for.
        Some(_) => {
            *reply = second.clone();
            *again = None;
            reply.take()
        }
        None => {
            let came = second.take()?;
            if good(&came) {
                return Some(came);
            }
            *again = None;
            None
        }
    }
}

/// A location inside a pack's folder.
fn join(base: &str, path: &str) -> String {
    format!("{}/{path}", base.trim_end_matches('/'))
}
