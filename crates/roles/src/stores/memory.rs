//! The memory store: what `MemoryStoreService` stands on. Quick, short-lived data
//! shared by every game server of a game, each item removed when it expires.
//!
//! There are two shapes. A map holds values by key, and lists them in order: a hash
//! map by key, a sorted map by a sort key first. A queue holds values by priority and
//! hands them out: a value read is hidden from other readers for a while, and either
//! removed by who read it or seen again.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::{GameId, RequestId, Version};

/// The longest an item may live, Roblox's 45 days.
pub const MAX_EXPIRY: Duration = Duration::from_secs(45 * 24 * 60 * 60);

/// The most items one sorted map or one queue holds.
pub const MAX_ITEMS: u64 = 1_000_000;

/// The most bytes the keys and values of one sorted map or one queue take: 100 MB.
pub const MAX_BYTES: u64 = 100 * 1024 * 1024;

/// Which kind of map a name is of. Maps of two kinds with one name share nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MapKind {
    /// Keys to values, listed by key.
    Hash,
    /// The same with a sort key, held to [`MAX_ITEMS`] and [`MAX_BYTES`].
    Sorted,
}

/// One map: the game's, by its name as given to `GetHashMap` or `GetSortedMap`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MapName {
    pub game: GameId,
    pub kind: MapKind,
    pub name: String,
}

/// One queue: the game's, by its name as given to `GetQueue`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct QueueName {
    pub game: GameId,
    pub name: String,
}

/// What a map's value is kept under.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MemoryKey {
    pub map: MapName,
    pub key: String,
}

impl MemoryKey {
    /// A key of a hash map.
    pub fn new(game: GameId, map: impl Into<String>, key: impl Into<String>) -> Self {
        MemoryKey {
            map: MapName {
                game,
                kind: MapKind::Hash,
                name: map.into(),
            },
            key: key.into(),
        }
    }

    /// A key of a sorted map.
    pub fn sorted(game: GameId, map: impl Into<String>, key: impl Into<String>) -> Self {
        let mut key = MemoryKey::new(game, map, key);
        key.map.kind = MapKind::Sorted;
        key
    }
}

/// What a sorted map sorts by before the key: numbers come first, then texts by their
/// bytes, then the items with none.
#[derive(Clone, Debug, PartialEq)]
pub enum SortKey {
    Number(f64),
    Text(String),
}

/// A map's value, what it is sorted by, and the write that put it there. The store
/// does not read the bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct MemoryEntry {
    pub value: Vec<u8>,
    pub sort_key: Option<SortKey>,
    pub version: Version,
}

/// A value to put in a map until it expires. A hash map takes no sort key.
#[derive(Clone, Debug, PartialEq)]
pub struct MemoryWrite {
    pub value: Vec<u8>,
    pub sort_key: Option<SortKey>,
    pub expires: Duration,
}

impl MemoryWrite {
    pub fn new(value: impl Into<Vec<u8>>, expires: Duration) -> Self {
        MemoryWrite {
            value: value.into(),
            sort_key: None,
            expires,
        }
    }
}

/// Where a list starts or ends. The place itself is not in the list: with a `key`,
/// that is the item with this sort key and key; without one, every item with this
/// sort key. A bound with neither bounds nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bound {
    pub sort_key: Option<SortKey>,
    pub key: Option<String>,
}

/// Which items of a map to list, in their order or the other way round.
#[derive(Clone, Debug, PartialEq)]
pub struct Range {
    pub map: MapName,
    pub ascending: bool,
    /// Only items above this in the order.
    pub lower: Bound,
    /// Only items below this in the order.
    pub upper: Bound,
    pub limit: u32,
}

/// One thing asked of a memory store.
#[derive(Clone, Debug, PartialEq)]
pub enum MemoryRequest {
    /// Reads a key: [`MemoryReply::Got`].
    Get(MemoryKey),
    /// Stores a value whatever was there: [`MemoryReply::Stored`].
    Set(MemoryKey, MemoryWrite),
    /// Removes a key: [`MemoryReply::Removed`].
    Remove(MemoryKey),
    /// Stores a value only if the key is still at `expected`; `None` expects it
    /// absent or expired. [`MemoryReply::Stored`], or [`MemoryError::Conflict`]
    /// holding what is there.
    WriteIf {
        key: MemoryKey,
        expected: Option<Version>,
        write: MemoryWrite,
    },
    /// Lists items of a map: [`MemoryReply::Items`].
    Range(Range),
    /// Counts the items of a map: [`MemoryReply::Size`].
    Size(MapName),
    /// Puts a value in a queue: [`MemoryReply::Added`]. A higher priority is read
    /// first, and of one priority the first added.
    Add {
        queue: QueueName,
        value: Vec<u8>,
        priority: f64,
        expires: Duration,
    },
    /// Reads up to `count` values from the front of a queue and hides them from
    /// every other read for a while: [`MemoryReply::Read`]. With `all_or_nothing`,
    /// reads nothing if there are fewer than `count`.
    Read {
        queue: QueueName,
        count: u32,
        all_or_nothing: bool,
        hidden_for: Duration,
    },
    /// Removes what a read hid, by the id it gave, unless it is seen again already:
    /// [`MemoryReply::Finished`].
    Finish { queue: QueueName, id: String },
    /// Counts the values in a queue, with those hidden or without:
    /// [`MemoryReply::Size`].
    QueueSize {
        queue: QueueName,
        without_hidden: bool,
    },
}

/// What a request that happened found or did.
#[derive(Clone, Debug, PartialEq)]
pub enum MemoryReply {
    Got(Option<MemoryEntry>),
    /// The version a value was stored with, and whether the key held one before.
    Stored {
        version: Version,
        existed: bool,
    },
    /// What the key held.
    Removed(Option<MemoryEntry>),
    /// Keys and what they hold, in the order asked for.
    Items(Vec<(String, MemoryEntry)>),
    Size(u64),
    Added,
    /// The values read and what names the read, which is empty if nothing was.
    Read {
        id: String,
        values: Vec<Vec<u8>>,
    },
    Finished,
}

/// A read or write did not happen.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum MemoryError {
    /// The key was written since the version the caller named. Holds what is there
    /// now.
    Conflict(Option<MemoryEntry>),
    /// The sorted map or queue holds [`MAX_ITEMS`] already.
    TooManyItems,
    /// The sorted map or queue would take more than [`MAX_BYTES`].
    TooManyBytes,
    /// The store could not answer.
    Failed(String),
}

impl fmt::Display for MemoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MemoryError::Conflict(_) => f.write_str("the key was written by someone else"),
            MemoryError::TooManyItems => f.write_str("the structure holds its most items"),
            MemoryError::TooManyBytes => f.write_str("the structure takes its most memory"),
            MemoryError::Failed(why) => write!(f, "the memory store failed: {why}"),
        }
    }
}

impl std::error::Error for MemoryError {}

/// How a request ended.
pub type MemoryResult = Result<MemoryReply, MemoryError>;

/// Maps and queues of bytes shared by a game's servers, whose items expire. It is
/// asked and polled as a [`DataStore`](crate::DataStore) is, with the same rules:
/// replies in the order asked, exactly one each, every write a version never given
/// before. An expiry of zero or past [`MAX_EXPIRY`] is a [`MemoryError::Failed`].
pub trait MemoryStore {
    fn request(&mut self, request: MemoryRequest) -> RequestId;
    fn poll(&mut self) -> Vec<(RequestId, MemoryResult)>;
}

/// Refuses an expiry Roblox would refuse.
pub fn check_expiry(expires: Duration) -> Result<(), MemoryError> {
    if expires.is_zero() || expires > MAX_EXPIRY {
        return Err(MemoryError::Failed(format!(
            "an expiry is more than 0 and at most 45 days, not {} seconds",
            expires.as_secs_f64()
        )));
    }
    Ok(())
}

/// An item's place in its map: bytes that compare as the items are ordered. The first
/// says what the item is sorted by; the key follows what it is sorted by.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position(pub Vec<u8>);

const NUMBER: u8 = 1;
const TEXT: u8 = 2;
const KEY_ALONE: u8 = 3;

/// A byte no key starts with, as no UTF-8 text holds it.
const PAST_EVERY_KEY: u8 = 0xFF;

impl Position {
    pub fn new(sort_key: Option<&SortKey>, key: &str) -> Self {
        let mut bytes = Position::start(sort_key);
        bytes.extend_from_slice(key.as_bytes());
        Position(bytes)
    }

    /// What the position of every item with a sort key starts with.
    fn start(sort_key: Option<&SortKey>) -> Vec<u8> {
        match sort_key {
            Some(SortKey::Number(n)) => {
                // Adding zero makes one of the two zeros. A number's bits compare as
                // the number does once the sign is turned round, and the rest of a
                // negative one.
                let bits = (n + 0.0).to_bits();
                let sign = 1 << 63;
                let bits = if bits & sign == 0 { bits | sign } else { !bits };
                let mut bytes = vec![NUMBER];
                bytes.extend_from_slice(&bits.to_be_bytes());
                bytes
            }
            Some(SortKey::Text(text)) => {
                // Two zero bytes end the text; one inside it is marked, and still
                // comes before any other byte.
                let mut bytes = vec![TEXT];
                for byte in text.bytes() {
                    bytes.push(byte);
                    if byte == 0 {
                        bytes.push(1);
                    }
                }
                bytes.extend_from_slice(&[0, 0]);
                bytes
            }
            None => vec![KEY_ALONE],
        }
    }

    /// The sort key and the key a position was made from.
    pub fn parts(&self) -> Option<(Option<SortKey>, String)> {
        let (kind, rest) = self.0.split_first()?;
        let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).ok();
        match *kind {
            NUMBER => {
                let (bits, key) = rest.split_first_chunk::<8>()?;
                let bits = u64::from_be_bytes(*bits);
                let sign = 1 << 63;
                let bits = if bits & sign == 0 { !bits } else { bits ^ sign };
                Some((Some(SortKey::Number(f64::from_bits(bits))), text(key)?))
            }
            TEXT => {
                let mut sort_key = Vec::new();
                let mut at = 0;
                loop {
                    match (*rest.get(at)?, rest.get(at + 1)) {
                        (0, Some(0)) => break,
                        (0, _) => {
                            sort_key.push(0);
                            at += 2;
                        }
                        (byte, _) => {
                            sort_key.push(byte);
                            at += 1;
                        }
                    }
                }
                let key = text(rest.get(at + 2..)?)?;
                Some((Some(SortKey::Text(text(&sort_key)?)), key))
            }
            KEY_ALONE => Some((None, text(rest)?)),
            _ => None,
        }
    }
}

impl Bound {
    /// The place an item must be past to be above the bound, if there is a bound.
    pub fn as_lower(&self) -> Option<Position> {
        match &self.key {
            Some(key) => Some(Position::new(self.sort_key.as_ref(), key)),
            None => self.sort_key.as_ref().map(|sort_key| {
                let mut bytes = Position::start(Some(sort_key));
                bytes.push(PAST_EVERY_KEY);
                Position(bytes)
            }),
        }
    }

    /// The place an item must be before to be below the bound, if there is a bound.
    pub fn as_upper(&self) -> Option<Position> {
        match &self.key {
            Some(key) => Some(Position::new(self.sort_key.as_ref(), key)),
            None => {
                let sort_key = self.sort_key.as_ref()?;
                Some(Position(Position::start(Some(sort_key))))
            }
        }
    }
}

/// Milliseconds on some clock that only goes forward.
pub type MemoryClock = Box<dyn Fn() -> u64 + Send>;

struct Item {
    value: Vec<u8>,
    version: Version,
    position: Position,
    expires: u64,
}

impl Item {
    fn entry(&self) -> MemoryEntry {
        MemoryEntry {
            value: self.value.clone(),
            sort_key: self.position.parts().and_then(|(sort_key, _)| sort_key),
            version: self.version,
        }
    }
}

#[derive(Default)]
struct Map {
    items: HashMap<String, Item>,
    order: BTreeMap<Position, String>,
    expiries: BTreeSet<(u64, String)>,
    bytes: u64,
}

impl Map {
    fn take(&mut self, key: &str) -> Option<Item> {
        let item = self.items.remove(key)?;
        self.order.remove(&item.position);
        self.expiries.remove(&(item.expires, key.to_owned()));
        self.bytes -= (key.len() + item.value.len()) as u64;
        Some(item)
    }

    fn put(&mut self, key: String, item: Item) {
        self.bytes += (key.len() + item.value.len()) as u64;
        self.order.insert(item.position.clone(), key.clone());
        self.expiries.insert((item.expires, key.clone()));
        self.items.insert(key, item);
    }

    fn expire(&mut self, now: u64) {
        while let Some((_, key)) = self.expiries.first().filter(|(at, _)| *at <= now) {
            let key = key.clone();
            self.take(&key);
        }
    }

    fn range(&self, range: &Range) -> Vec<(String, MemoryEntry)> {
        use std::ops::Bound::{Excluded, Unbounded};
        let (lower, upper) = (range.lower.as_lower(), range.upper.as_upper());
        // A range that ends before it starts is empty, which the tree does not take.
        if let (Some(lower), Some(upper)) = (&lower, &upper) {
            if lower >= upper {
                return Vec::new();
            }
        }
        let found = self.order.range((
            lower.map_or(Unbounded, Excluded),
            upper.map_or(Unbounded, Excluded),
        ));
        let entry = |(_, key): (&Position, &String)| {
            let item = self.items.get(key)?;
            Some((key.clone(), item.entry()))
        };
        let limit = range.limit as usize;
        match range.ascending {
            true => found.take(limit).filter_map(entry).collect(),
            false => found.rev().take(limit).filter_map(entry).collect(),
        }
    }
}

struct Queued {
    value: Vec<u8>,
    /// Where it is in the queue: lower is nearer the front.
    place: (Position, u64),
    expires: u64,
    /// While it is hidden, until when and by which read.
    hidden: Option<(u64, u64)>,
}

#[derive(Default)]
struct Queue {
    items: HashMap<u64, Queued>,
    /// What can be read, front first.
    seen: BTreeSet<(Position, u64)>,
    hidden: BTreeSet<(u64, u64)>,
    expiries: BTreeSet<(u64, u64)>,
    bytes: u64,
}

impl Queue {
    fn take(&mut self, id: u64) {
        let Some(item) = self.items.remove(&id) else {
            return;
        };
        self.seen.remove(&item.place);
        if let Some((until, _)) = item.hidden {
            self.hidden.remove(&(until, id));
        }
        self.expiries.remove(&(item.expires, id));
        self.bytes -= item.value.len() as u64;
    }

    fn expire(&mut self, now: u64) {
        while let Some((_, id)) = self.expiries.first().filter(|(at, _)| *at <= now) {
            self.take(*id);
        }
        while let Some((until, id)) = self.hidden.first().copied() {
            if until > now {
                break;
            }
            self.hidden.remove(&(until, id));
            if let Some(item) = self.items.get_mut(&id) {
                item.hidden = None;
                self.seen.insert(item.place.clone());
            }
        }
    }
}

struct Shared {
    clock: MemoryClock,
    maps: HashMap<MapName, Map>,
    queues: HashMap<QueueName, Queue>,
    /// The last version, queue item or read given out.
    last: u64,
}

/// The id a read gives, which names the read and what it read.
pub fn read_id(read: u64, items: impl IntoIterator<Item = u64>) -> String {
    let mut id = read.to_string();
    for item in items {
        id.push('-');
        id.push_str(&item.to_string());
    }
    id
}

/// The read and the items an id names, or `None` if no read gave it.
pub fn parse_read_id(id: &str) -> Option<(u64, Vec<u64>)> {
    let mut parts = id.split('-').map(|part| part.parse().ok());
    let read = parts.next()??;
    Some((read, parts.collect::<Option<Vec<u64>>>()?))
}

/// Whether one more item, or `more` bytes, still fit.
fn check_room(items: u64, bytes: u64) -> Result<(), MemoryError> {
    if items > MAX_ITEMS {
        Err(MemoryError::TooManyItems)
    } else if bytes > MAX_BYTES {
        Err(MemoryError::TooManyBytes)
    } else {
        Ok(())
    }
}

impl Shared {
    fn next(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    fn after(&self, expires: Duration) -> u64 {
        (self.clock)().saturating_add((expires.as_millis() as u64).max(1))
    }

    fn map(&mut self, name: &MapName) -> &mut Map {
        let now = (self.clock)();
        let map = self.maps.entry(name.clone()).or_default();
        map.expire(now);
        map
    }

    fn queue(&mut self, name: &QueueName) -> &mut Queue {
        let now = (self.clock)();
        let queue = self.queues.entry(name.clone()).or_default();
        queue.expire(now);
        queue
    }

    fn write(
        &mut self,
        key: MemoryKey,
        expected: Option<Option<Version>>,
        write: MemoryWrite,
    ) -> MemoryResult {
        check_expiry(write.expires)?;
        let version = Version(self.next());
        let expires = self.after(write.expires);
        let map = self.map(&key.map);
        let before = map.items.get(&key.key);
        if let Some(expected) = expected {
            if before.map(|item| item.version) != expected {
                return Err(MemoryError::Conflict(before.map(Item::entry)));
            }
        }
        let existed = before.is_some();
        if key.map.kind == MapKind::Sorted {
            let old = before.map_or(0, |item| (key.key.len() + item.value.len()) as u64);
            let new = (key.key.len() + write.value.len()) as u64;
            let items = map.items.len() as u64 + u64::from(!existed);
            // A write that takes no more than before always fits.
            if new > old || !existed {
                check_room(items, map.bytes - old + new)?;
            }
        }
        map.take(&key.key);
        let item = Item {
            value: write.value,
            version,
            position: Position::new(write.sort_key.as_ref(), &key.key),
            expires,
        };
        map.put(key.key, item);
        Ok(MemoryReply::Stored { version, existed })
    }

    fn carry_out(&mut self, request: MemoryRequest) -> MemoryResult {
        Ok(match request {
            MemoryRequest::Get(key) => {
                let found = self.map(&key.map).items.get(&key.key);
                MemoryReply::Got(found.map(Item::entry))
            }
            MemoryRequest::Set(key, write) => return self.write(key, None, write),
            MemoryRequest::Remove(key) => {
                let removed = self.map(&key.map).take(&key.key);
                MemoryReply::Removed(removed.as_ref().map(Item::entry))
            }
            MemoryRequest::WriteIf {
                key,
                expected,
                write,
            } => return self.write(key, Some(expected), write),
            MemoryRequest::Range(range) => MemoryReply::Items(self.map(&range.map).range(&range)),
            MemoryRequest::Size(map) => MemoryReply::Size(self.map(&map).items.len() as u64),
            MemoryRequest::Add {
                queue,
                value,
                priority,
                expires,
            } => {
                check_expiry(expires)?;
                let id = self.next();
                let expires = self.after(expires);
                let queue = self.queue(&queue);
                check_room(
                    queue.items.len() as u64 + 1,
                    queue.bytes + value.len() as u64,
                )?;
                let front = SortKey::Number(-priority);
                let place = (Position::new(Some(&front), ""), id);
                queue.bytes += value.len() as u64;
                queue.seen.insert(place.clone());
                queue.expiries.insert((expires, id));
                let item = Queued {
                    value,
                    place,
                    expires,
                    hidden: None,
                };
                queue.items.insert(id, item);
                MemoryReply::Added
            }
            MemoryRequest::Read {
                queue,
                count,
                all_or_nothing,
                hidden_for,
            } => {
                let read = self.next();
                let until = self.after(hidden_for);
                let queue = self.queue(&queue);
                let places: Vec<_> = queue.seen.iter().take(count as usize).cloned().collect();
                if places.is_empty() || (all_or_nothing && places.len() < count as usize) {
                    return Ok(MemoryReply::Read {
                        id: String::new(),
                        values: Vec::new(),
                    });
                }
                let mut values = Vec::with_capacity(places.len());
                for place in &places {
                    queue.seen.remove(place);
                    queue.hidden.insert((until, place.1));
                    if let Some(item) = queue.items.get_mut(&place.1) {
                        item.hidden = Some((until, read));
                        values.push(item.value.clone());
                    }
                }
                MemoryReply::Read {
                    id: read_id(read, places.into_iter().map(|(_, id)| id)),
                    values,
                }
            }
            MemoryRequest::Finish { queue, id } => {
                let queue = self.queue(&queue);
                let (read, items) = parse_read_id(&id).unwrap_or_default();
                for id in items {
                    let hidden = queue.items.get(&id).and_then(|item| item.hidden);
                    if hidden.is_some_and(|(_, by)| by == read) {
                        queue.take(id);
                    }
                }
                MemoryReply::Finished
            }
            MemoryRequest::QueueSize {
                queue,
                without_hidden,
            } => {
                let queue = self.queue(&queue);
                MemoryReply::Size(match without_hidden {
                    true => queue.seen.len(),
                    false => queue.items.len(),
                } as u64)
            }
        })
    }
}

/// A memory store shared by the game servers of one process, on a clock it is
/// given. Each server gets a handle from [`connect`](InProcessMemoryHub::connect).
/// It may be shared between threads.
#[derive(Clone)]
pub struct InProcessMemoryHub {
    shared: Arc<Mutex<Shared>>,
}

impl InProcessMemoryHub {
    pub fn new(clock: MemoryClock) -> Self {
        InProcessMemoryHub {
            shared: Arc::new(Mutex::new(Shared {
                clock,
                maps: HashMap::new(),
                queues: HashMap::new(),
                last: 0,
            })),
        }
    }

    pub fn connect(&self) -> InProcessMemoryStore {
        InProcessMemoryStore {
            shared: self.shared.clone(),
            last_request: 0,
            queued: Vec::new(),
        }
    }
}

/// One handle on an [`InProcessMemoryHub`]. A request is carried out by the next
/// poll, never as it is made.
pub struct InProcessMemoryStore {
    shared: Arc<Mutex<Shared>>,
    last_request: u64,
    queued: Vec<(RequestId, MemoryRequest)>,
}

impl MemoryStore for InProcessMemoryStore {
    fn request(&mut self, request: MemoryRequest) -> RequestId {
        self.last_request += 1;
        let id = RequestId(self.last_request);
        self.queued.push((id, request));
        id
    }

    fn poll(&mut self) -> Vec<(RequestId, MemoryResult)> {
        let mut shared = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut self.queued)
            .into_iter()
            .map(|(id, request)| (id, shared.carry_out(request)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[expect(
        clippy::disallowed_types,
        reason = "the test's clock is the real one, for the expiry check"
    )]
    fn hub() -> InProcessMemoryHub {
        let start = std::time::Instant::now();
        InProcessMemoryHub::new(Box::new(move || start.elapsed().as_millis() as u64))
    }

    crate::memory_store_conformance!(hub(), |hub: &InProcessMemoryHub| hub.connect());

    #[test]
    fn positions_are_in_the_order_of_what_they_are_made_from() {
        let number = |n: f64| Some(SortKey::Number(n));
        let text = |t: &str| Some(SortKey::Text(t.to_owned()));
        let ordered = [
            (number(f64::NEG_INFINITY), "a"),
            (number(-2.5), "a"),
            (number(-1.0), "b"),
            (number(0.0), "a"),
            (number(0.0), "b"),
            (number(1e-300), "a"),
            (number(3.0), "a"),
            (number(f64::INFINITY), "a"),
            (text(""), "z"),
            (text("\0"), "a"),
            (text("a"), "a"),
            (text("a"), "b"),
            (text("a\0"), "a"),
            (text("ab"), "a"),
            (text("\u{e9}"), "a"),
            (None, "A"),
            (None, "a"),
        ];
        let made: Vec<Position> = ordered
            .iter()
            .map(|(sort_key, key)| Position::new(sort_key.as_ref(), key))
            .collect();
        assert!(made.windows(2).all(|pair| pair[0] < pair[1]));
        for (position, (sort_key, key)) in made.iter().zip(ordered) {
            assert_eq!(position.parts(), Some((sort_key, key.to_owned())));
        }
        assert_eq!(
            Position::new(number(-0.0).as_ref(), "a"),
            Position::new(number(0.0).as_ref(), "a")
        );
    }

    #[test]
    fn a_full_structure_takes_no_more_but_can_still_shrink() {
        let hub = InProcessMemoryHub::new(Box::new(|| 0));
        let mut shared = hub.shared.lock().unwrap();
        let minute = Duration::from_secs(60);
        let big = vec![0; (MAX_BYTES / 2) as usize];
        let mut set = |key: &str, value: Vec<u8>| {
            let key = MemoryKey::sorted(GameId(1), "m", key);
            shared.carry_out(MemoryRequest::Set(key, MemoryWrite::new(value, minute)))
        };
        set("a", big.clone()).unwrap();
        assert_eq!(set("b", big.clone()), Err(MemoryError::TooManyBytes));
        set("b", vec![0; 100]).unwrap();
        set("a", vec![0; 100]).unwrap();
        set("b", big.clone()).unwrap();
        // A hash map has no such limit.
        for key in ["a", "b", "c"] {
            let key = MemoryKey::new(GameId(1), "m", key);
            let write = MemoryWrite::new(big.clone(), minute);
            shared.carry_out(MemoryRequest::Set(key, write)).unwrap();
        }
        assert_eq!(check_room(MAX_ITEMS + 1, 0), Err(MemoryError::TooManyItems));
    }
}
