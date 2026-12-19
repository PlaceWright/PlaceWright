//! The loader: asks for assets by content id and hands them over as they arrive,
//! from a pack on disk or over HTTP alike.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::bundle::{Trailer, TRAILER_LEN};
use crate::encoding;
use crate::fetch::{Fetch, FetchError, Reply, Span};
use crate::hash::Hash;
use crate::index::{Index, IndexError, Piece, Side, VERSION};
use crate::{piece_path, INDEX_PATH};

/// How long one try at a fetch may take, in seconds, before it is given up and tried
/// again.
pub const ATTEMPT_TIMEOUT: f64 = 30.0;

/// How many times a fetch is tried before its asset fails.
pub const MAX_ATTEMPTS: u32 = 4;

/// How long to wait before the second, third and fourth tries, in seconds.
pub const RETRY_DELAYS: [f64; 3] = [1.0, 3.0, 9.0];

/// How many fetches run at once: what a browser allows to one host over HTTP/1.1.
pub const MAX_IN_FLIGHT: usize = 6;

/// How often one poll goes round, so that answers that come at once are handed over
/// in the same poll.
const ROUNDS: usize = 16;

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
    },
    /// Waiting to be tried again.
    Resting {
        until: f64,
    },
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
    Ready(Index),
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
/// of a newer version and a pack of another build are not.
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
        }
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
    /// later poll, once, however many times it is asked for meanwhile.
    pub fn request(&mut self, id: &str) {
        if !self.asked.insert(id.to_owned()) {
            return;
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
        let mut moved = false;
        let mut jobs = std::mem::take(&mut self.jobs);
        let mut kept = Vec::new();
        for mut job in jobs.drain(..) {
            let answer = match &job.state {
                State::Flying { reply, since } => match reply.take() {
                    Some(answer) => Some(answer.map_err(|error| (error, false))),
                    None if now - since > ATTEMPT_TIMEOUT => {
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
                Ok(bytes) => self.take(job.target, bytes, job.tries),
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
            if flying >= MAX_IN_FLIGHT {
                break;
            }
            if matches!(job.state, State::Ready) {
                let (location, span) = self.location_of(job.target);
                let reply = Reply::new();
                self.fetch.fetch(&location, span, reply.clone());
                job.state = State::Flying { reply, since: now };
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

    fn piece(&self, hash: Hash) -> Option<&Piece> {
        self.index().and_then(|index| index.pieces.get(&hash))
    }

    /// Takes what came for a target.
    fn take(&mut self, target: Target, bytes: Vec<u8>, tries: u32) -> Outcome {
        let (location, span) = self.location_of(target);
        let bytes = cut(bytes, span);
        match target {
            Target::Trailer => match Trailer::read(&bytes) {
                Some(trailer) if u32::from(trailer.version) > VERSION => {
                    Outcome::Fail(LoadError::Index(IndexError::Newer {
                        version: u32::from(trailer.version),
                    }))
                }
                Some(trailer) => {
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
                    if let Some(ours) = self
                        .build
                        .as_ref()
                        .filter(|ours| !crate::build_fits(&index.build, ours))
                    {
                        return Outcome::Fail(LoadError::WrongBuild {
                            pack: index.build,
                            ours: ours.clone(),
                        });
                    }
                    if let Some(side) = self.side.filter(|side| !index.sides.has(*side)) {
                        return Outcome::Fail(LoadError::WrongSide(side));
                    }
                    self.index = IndexState::Ready(index);
                    for id in self.asked.clone() {
                        self.route(id);
                    }
                    Outcome::Done
                }
                Err(IndexError::Damaged(why)) => Outcome::Retry(LoadError::Corrupt {
                    location,
                    why,
                    tries,
                }),
                Err(error) => Outcome::Fail(LoadError::Index(error)),
            },
            Target::Piece(hash) => {
                let Some(piece) = self.piece(hash).cloned() else {
                    return Outcome::Done;
                };
                let got = bytes.len() as u64;
                if got < piece.stored_size {
                    return Outcome::Retry(LoadError::Truncated {
                        location,
                        expected: piece.stored_size,
                        got,
                        tries,
                    });
                }
                if got > piece.stored_size || Hash::of(&bytes) != hash {
                    return Outcome::Retry(LoadError::Corrupt {
                        location,
                        why: "its bytes are not the ones the index names".to_owned(),
                        tries,
                    });
                }
                match encoding::decode(bytes, piece.encoding, piece.size) {
                    Ok(bytes) => {
                        for id in self.waiting.remove(&hash).unwrap_or_default() {
                            self.finish(id, Ok(bytes.clone()));
                        }
                        Outcome::Done
                    }
                    Err(why) => Outcome::Retry(LoadError::Corrupt {
                        location,
                        why,
                        tries,
                    }),
                }
            }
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
                for id in std::mem::take(&mut self.asked) {
                    self.done.push(Loaded {
                        id,
                        result: Err(error.clone()),
                    });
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
        self.done.push(Loaded { id, result });
    }
}

/// A location inside a pack's folder.
fn join(base: &str, path: &str) -> String {
    format!("{}/{path}", base.trim_end_matches('/'))
}

/// The span asked for, out of what came: a host that cannot serve spans sends the
/// whole file.
fn cut(bytes: Vec<u8>, span: Option<Span>) -> Vec<u8> {
    let len = bytes.len() as u64;
    match span {
        Some(Span::At { start, len: want }) if len > want && len >= start + want => {
            bytes[start as usize..(start + want) as usize].to_vec()
        }
        Some(Span::Last { len: want }) if len > want => bytes[(len - want) as usize..].to_vec(),
        _ => bytes,
    }
}
