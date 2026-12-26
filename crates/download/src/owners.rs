//! Which key to ask with. A project may use assets of the developer's own account and
//! of groups, and one key may not reach them all. Each asset is asked for with each key
//! in turn, the one that worked for the asset's owner first, so a key that is wrong for
//! an owner is not asked with again once the right one is known.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Mutex;

use crate::fetch::lock;
use crate::{Downloader, Failure, NamedKey};

/// Whose an asset is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum OwnerId {
    User(u64),
    Group(u64),
}

/// Whose an asset is, with a group's name where it is known.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Owner {
    pub id: OwnerId,
    pub name: Option<String>,
}

impl Owner {
    /// Whether this is the account Roblox itself keeps its own assets under, user 1.
    pub fn is_roblox(&self) -> bool {
        self.id == OwnerId::User(1)
    }
}

impl fmt::Display for Owner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.id, &self.name) {
            (OwnerId::User(id), _) => write!(f, "user {id}"),
            (OwnerId::Group(id), Some(name)) => write!(f, "group {name} ({id})"),
            (OwnerId::Group(id), None) => write!(f, "group {id}"),
        }
    }
}

/// How many times a key may fail to tell an owner, having told none, before it is asked
/// no more: it lacks the scope for it.
const TELLS_NOTHING: usize = 3;

#[derive(Default)]
struct Learned {
    /// Keys the service refused outright, by their place in the list.
    dead: HashSet<usize>,
    /// The key that last worked for each owner; for `None`, for any asset at all.
    worked: HashMap<Option<OwnerId>, usize>,
    owners: HashMap<u64, OwnerId>,
    names: HashMap<u64, Option<String>>,
    /// How often each key failed to tell an owner; absent once it told one.
    untold: HashMap<usize, usize>,
    told: HashSet<usize>,
    /// Whether a key was refused for want of the scope.
    no_scope: bool,
}

/// The keys of one run, and what it has learnt of them.
pub(crate) struct Keys<'a> {
    keys: &'a [NamedKey],
    downloader: &'a dyn Downloader,
    learned: Mutex<Learned>,
    /// Told of a key refused outright, once for each.
    refused: &'a (dyn Fn(&str) + Sync),
}

impl<'a> Keys<'a> {
    pub(crate) fn new(
        keys: &'a [NamedKey],
        downloader: &'a dyn Downloader,
        refused: &'a (dyn Fn(&str) + Sync),
    ) -> Keys<'a> {
        Keys {
            keys,
            downloader,
            learned: Mutex::default(),
            refused,
        }
    }

    /// The keys not refused, the likeliest for an owner first.
    fn order(&self, owner: Option<OwnerId>) -> Vec<usize> {
        let learned = lock(&self.learned);
        let mut order: Vec<usize> = (0..self.keys.len())
            .filter(|at| !learned.dead.contains(at))
            .collect();
        let first = |of: &Option<OwnerId>| learned.worked.get(of).copied();
        let likely = [first(&owner), first(&None)];
        // The sort keeps the developer's own order for the rest.
        order.sort_by_key(|at| likely.iter().position(|l| *l == Some(*at)).unwrap_or(2));
        order
    }

    fn kill(&self, at: usize) {
        if lock(&self.learned).dead.insert(at) {
            (self.refused)(&self.keys[at].name);
        }
    }

    /// Whose an asset is, if any key can tell.
    fn owner(&self, id: u64) -> Result<Option<OwnerId>, Failure> {
        if let Some(owner) = lock(&self.learned).owners.get(&id) {
            return Ok(Some(*owner));
        }
        for at in self.order(None) {
            let tells = lock(&self.learned)
                .untold
                .get(&at)
                .is_none_or(|times| *times < TELLS_NOTHING);
            if !tells {
                continue;
            }
            match self.downloader.owner(id, &self.keys[at].key) {
                Ok(owner) => {
                    let mut learned = lock(&self.learned);
                    learned.told.insert(at);
                    learned.untold.remove(&at);
                    if let Some(owner) = owner {
                        learned.owners.insert(id, owner);
                        return Ok(Some(owner));
                    }
                }
                Err(failure) if failure.passes() => return Err(failure),
                Err(_) => {
                    let mut learned = lock(&self.learned);
                    if !learned.told.contains(&at) {
                        *learned.untold.entry(at).or_default() += 1;
                    }
                }
            }
        }
        Ok(None)
    }

    /// An owner with its name, asked for once.
    fn named(&self, id: OwnerId) -> Owner {
        let OwnerId::Group(group) = id else {
            return Owner { id, name: None };
        };
        let known = lock(&self.learned).names.get(&group).cloned();
        let name = known.unwrap_or_else(|| {
            let name = self
                .order(None)
                .first()
                .and_then(|at| self.downloader.group_name(group, &self.keys[*at].key));
            lock(&self.learned).names.insert(group, name.clone());
            name
        });
        Owner { id, name }
    }

    /// Asks for an asset with each key until one gives it. `tried` holds the keys that
    /// were refused it already, for a try after one that may pass.
    pub(crate) fn download(
        &self,
        id: u64,
        tried: &mut HashMap<usize, Failure>,
    ) -> Result<Vec<u8>, Failure> {
        if self.keys.is_empty() {
            return Err(Failure::NeedsKey);
        }
        // With one key there is nothing to choose, so the owner is asked for only when
        // that key is refused.
        let owner = match self.keys.len() {
            1 => None,
            _ => self.owner(id)?,
        };
        for at in self.order(owner) {
            if tried.contains_key(&at) {
                continue;
            }
            match self.downloader.download(id, &self.keys[at].key) {
                Ok(bytes) => {
                    let mut learned = lock(&self.learned);
                    learned.worked.insert(owner, at);
                    learned.worked.insert(None, at);
                    return Ok(bytes);
                }
                Err(Failure::KeyRefused) => self.kill(at),
                Err(Failure::MissingScope) => {
                    lock(&self.learned).no_scope = true;
                    self.kill(at);
                }
                Err(failure) if failure.passes() => return Err(failure),
                Err(failure) => {
                    let of_asset = failure == Failure::Moderated;
                    tried.insert(at, failure);
                    if of_asset {
                        break;
                    }
                }
            }
        }
        // What the keys said together: the one that says most of the asset.
        let said = tried.values().min_by_key(|failure| match failure {
            Failure::Moderated => 0,
            Failure::NotPermitted(_) => 1,
            Failure::NotFound => 2,
            _ => 3,
        });
        Err(match said {
            None if lock(&self.learned).no_scope => Failure::MissingScope,
            None => Failure::KeyRefused,
            Some(Failure::NotPermitted(_)) => {
                Failure::NotPermitted(self.owner(id)?.map(|owner| self.named(owner)))
            }
            // An asset with an owner is there: it is the keys that cannot have it.
            Some(Failure::NotFound) => match self.owner(id)? {
                Some(owner) => Failure::NotPermitted(Some(self.named(owner))),
                None => Failure::NotFound,
            },
            Some(other) => other.clone(),
        })
    }
}
