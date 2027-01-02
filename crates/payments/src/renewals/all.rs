//! Cancels every subscription of a game, for a developer who closes it or no longer takes
//! payments through a provider.

use std::collections::{BTreeMap, BTreeSet};

use placewright_roles::{
    DataError, DataReply, DataRequest, DataResult, Standing, Subscription, SubscriptionId, Version,
};

use super::{Log, Renewals, MINUTE_MS};

/// How many ids are read at once.
const AT_ONCE: u32 = 50;

/// How often one is tried while another keeps changing its record.
const TRIES: usize = 5;

/// How often all of them are gone through: again for those that could not be cancelled, and
/// for those that began meanwhile.
const PASSES: usize = 3;

/// How long, and how often, the provider may fail without a break before it is asked no more.
const GIVE_UP_MS: u64 = MINUTE_MS;
const GIVE_UP_AFTER: usize = 3;

type Ask<'a> = &'a mut dyn FnMut(DataRequest) -> DataResult;

/// The subscriptions of a game that may still be charged for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Chargeable {
    pub subscriptions: usize,
    /// How many players have them.
    pub players: usize,
    /// How many records cannot be read, so that it is not known of them.
    pub unreadable: usize,
}

/// A subscription that may still be charged for after all were to be cancelled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Left {
    pub user: i64,
    /// The number of the subscription's id.
    pub item: i64,
    /// What it is called, and the provider's own name for it; none for a record that cannot be
    /// read.
    pub name: Option<String>,
    pub begun: Option<String>,
    pub why: String,
}

/// What became of them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CancelledAll {
    pub cancelled: usize,
    pub left: Vec<Left>,
}

/// What there is at an id.
enum Found {
    /// Nothing that may be charged for.
    Nothing,
    /// One whose player may still agree, and has not.
    NotAgreed(Subscription, Version),
    Chargeable(Subscription, Version),
    Unreadable,
}

/// Those that are written down as to be cancelled, and those whose records cannot be read.
#[derive(Default)]
struct Marked {
    chargeable: Vec<(SubscriptionId, Subscription)>,
    unreadable: Vec<SubscriptionId>,
}

/// Whether the provider has been failing without a break, and since when.
#[derive(Default)]
struct Outage {
    since_ms: Option<u64>,
    count: usize,
}

impl Outage {
    /// Notes how one went. Gives whether the provider is to be asked no more.
    fn hear(&mut self, failed: bool, now_ms: u64) -> bool {
        if !failed {
            *self = Outage::default();
            return false;
        }
        self.count += 1;
        let since = *self.since_ms.get_or_insert(now_ms);
        self.count >= GIVE_UP_AFTER && now_ms >= since + GIVE_UP_MS
    }
}

impl Renewals {
    /// Counts those that may still be charged for, and changes nothing.
    pub fn chargeable(&self, ask: Ask, now_ms: &dyn Fn() -> u64) -> Result<Chargeable, DataError> {
        let mut count = Chargeable::default();
        let mut players = BTreeSet::new();
        for id in self.ids(ask, now_ms())? {
            match find(ask, &id)? {
                Found::Nothing | Found::NotAgreed(..) => {}
                Found::Chargeable(..) => {
                    count.subscriptions += 1;
                    players.insert(id.user);
                }
                Found::Unreadable => count.unreadable += 1,
            }
        }
        count.players = players.len();
        Ok(count)
    }

    /// Cancels every one of them; what is paid stays paid. All are first written down as to be
    /// cancelled, so that the game's servers go on with it if this is stopped. `tell` is told
    /// how many of how many were gone through. It may be done again at any time, and beside
    /// any number of servers.
    pub fn cancel_all(
        &mut self,
        ask: Ask,
        now_ms: &dyn Fn() -> u64,
        tell: &mut dyn FnMut(usize, usize),
    ) -> Result<CancelledAll, DataError> {
        let key = |id: &SubscriptionId| (id.user, id.item);
        let mut met = BTreeSet::new();
        let mut whys = BTreeMap::new();
        let mut outage = Outage::default();
        let mut is_down = false;
        let mut pass = 0;
        // The last time they are counted and written down, and not asked after.
        let marked = loop {
            let marked = self.mark_all(ask, now_ms)?;
            met.extend(marked.chargeable.iter().map(|(id, _)| key(id)));
            if marked.chargeable.is_empty() || is_down || pass == PASSES {
                break marked;
            }
            pass += 1;
            let count = marked.chargeable.len();
            let mut last = String::new();
            for (index, (id, _)) in marked.chargeable.iter().enumerate() {
                if is_down {
                    whys.insert(key(id), last.clone());
                    continue;
                }
                let (why, failed) = self.cancel_one(ask, now_ms, id)?;
                if let Some(why) = why {
                    last.clone_from(&why);
                    whys.insert(key(id), why);
                }
                is_down = outage.hear(failed, now_ms());
                tell(index + 1, count);
            }
        };
        let cancelled = met.len() - marked.chargeable.len();
        let left = marked.chargeable.into_iter().map(|(id, record)| Left {
            user: id.user,
            item: id.item,
            name: Some(record.name.clone()),
            begun: Some(record.called().to_owned()).filter(|called| called != "none"),
            why: whys
                .remove(&key(&id))
                .unwrap_or_else(|| "it began while this ran".to_owned()),
        });
        let unreadable = marked.unreadable.into_iter().map(|id| Left {
            user: id.user,
            item: id.item,
            name: None,
            begun: None,
            why: "its record cannot be read".to_owned(),
        });
        Ok(CancelledAll {
            cancelled,
            left: left.chain(unreadable).collect(),
        })
    }

    /// Every id there is, in an order that no renewal changes.
    fn ids(&self, ask: Ask, now_ms: u64) -> Result<Vec<SubscriptionId>, DataError> {
        let mut all: Vec<SubscriptionId> = Vec::new();
        loop {
            let list = SubscriptionId::list(self.game, all.last(), AT_ONCE, now_ms);
            let more = SubscriptionId::listed(self.game, ask(list)?);
            if more.is_empty() {
                return Ok(all);
            }
            all.extend(more);
        }
    }

    fn mark_all(&self, ask: Ask, now_ms: &dyn Fn() -> u64) -> Result<Marked, DataError> {
        let mut all = Marked::default();
        for id in self.ids(ask, now_ms())? {
            match mark(ask, now_ms(), &id)? {
                Found::Nothing | Found::NotAgreed(..) => {}
                Found::Chargeable(record, _) => all.chargeable.push((id, record)),
                Found::Unreadable => all.unreadable.push(id),
            }
        }
        Ok(all)
    }

    /// Has the provider stop one. Gives why it may still be charged for, if it may, and
    /// whether that is for the provider's not answering.
    fn cancel_one(
        &mut self,
        ask: Ask,
        now_ms: &dyn Fn() -> u64,
        id: &SubscriptionId,
    ) -> Result<(Option<String>, bool), DataError> {
        for _ in 0..TRIES {
            let Found::Chargeable(record, version) = mark(ask, now_ms(), id)? else {
                return Ok((None, false));
            };
            let mut log = Log::default();
            let due = (id.clone(), record, version);
            let has_asked = self.tend(ask, now_ms, due, &mut log)?;
            let Found::Chargeable(record, _) = find(ask, id)? else {
                return Ok((None, false));
            };
            if log.last.is_some() {
                return Ok((log.last, true));
            }
            if has_asked && record.to_cancel && record.standing == Standing::Agreed {
                let why = "its player has just agreed to it and the payments have not begun: it \
                           is cancelled as soon as they do, and given up if they have not within \
                           four days";
                return Ok((Some(why.to_owned()), false));
            }
        }
        Ok((Some("it is being changed elsewhere".to_owned()), false))
    }
}

fn find(ask: Ask, id: &SubscriptionId) -> Result<Found, DataError> {
    let DataReply::Got(entry) = ask(id.get())? else {
        return Ok(Found::Unreadable);
    };
    Ok(match SubscriptionId::found(entry.as_ref()) {
        (_, None) => Found::Nothing,
        (None, Some(_)) => Found::Unreadable,
        // Nobody is charged for a test.
        (Some(record), _) if record.is_test() => Found::Nothing,
        (Some(record), Some(version)) => match record.standing {
            Standing::Made | Standing::Pending => Found::NotAgreed(record, version),
            _ if record.may_charge() => Found::Chargeable(record, version),
            _ => Found::Nothing,
        },
    })
}

/// Writes down that one is to be cancelled. One whose player has not agreed yet is ended, so
/// that no server has it begin.
fn mark(ask: Ask, now_ms: u64, id: &SubscriptionId) -> Result<Found, DataError> {
    let mut tries = 0;
    loop {
        let (record, version) = match find(ask, id)? {
            Found::Chargeable(mut record, version) if !record.to_cancel => {
                record.to_cancel = true;
                (record, version)
            }
            Found::NotAgreed(mut record, version) => {
                record.lose(now_ms);
                (record, version)
            }
            found => return Ok(found),
        };
        tries += 1;
        match ask(record.request(id, Some(version), now_ms)) {
            Ok(DataReply::Stored(version, _)) if record.may_charge() => {
                return Ok(Found::Chargeable(record, version));
            }
            Ok(_) => return Ok(Found::Nothing),
            // Changed since it was read.
            Err(DataError::Conflict(_)) if tries < TRIES => {}
            Err(DataError::Conflict(_)) => return Ok(Found::Chargeable(record, version)),
            Err(error) => return Err(error),
        }
    }
}
