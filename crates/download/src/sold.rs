//! What the developer products and game passes of a game are called and cost, asked of the
//! service that keeps them. Nothing here is written to disk: what comes is for the
//! project's own list.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use placewright_roles::Goods;

use crate::fetch::{lock, run, Asking, Fetching, Pace};
use crate::{ApiKey, Failure, NamedKey};

/// The scope a key needs to look a product up.
pub const PRODUCT_SCOPE: &str = "developer-product:read";

/// The scope a key needs to look a pass up.
pub const PASS_SCOPE: &str = "game-pass:read";

/// The scope a key needs to look a subscription up.
pub const SUBSCRIPTION_SCOPE: &str = "universe.subscription-product:read";

/// The scope a key needs to look one of these up.
pub fn scope_of(goods: Goods) -> &'static str {
    match goods {
        Goods::Product => PRODUCT_SCOPE,
        Goods::Pass => PASS_SCOPE,
        Goods::Subscription => SUBSCRIPTION_SCOPE,
    }
}

/// What the service says of a product or a pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Details {
    pub name: String,
    pub description: String,
    /// Its price in Robux; none for one that is not for sale.
    pub robux: Option<u64>,
    /// The asset id of its icon.
    pub icon: Option<u64>,
}

/// Where products and passes are looked up: one's details for its id.
pub trait Catalog: Send + Sync {
    /// Looks one up with a key, waiting for it. `experience` is the game's id.
    fn details(
        &self,
        experience: u64,
        goods: Goods,
        id: u64,
        key: &ApiKey,
    ) -> Result<Details, Failure>;
}

/// What to look up.
#[derive(Clone, Debug)]
pub struct Lookup {
    pub experience: u64,
    pub sold: Vec<(Goods, u64)>,
    /// The keys to ask with, in the order to try them.
    pub keys: Vec<NamedKey>,
}

/// What happened, as it happens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Started(Goods, u64),
    Came(Goods, u64, Details),
    Failed(Goods, u64, Failure),
}

/// Starts looking up on a thread of its own.
pub fn look_up(lookup: Lookup, catalog: Arc<dyn Catalog>, pace: Pace) -> Fetching<Answer> {
    Fetching::on_a_thread("products", move |stop, say| {
        look_up_here(&lookup, &*catalog, pace, stop, say);
    })
}

/// Looks each up, saying what happens, and returns when all are done or `stop` is set.
pub fn look_up_here(
    lookup: &Lookup,
    catalog: &dyn Catalog,
    pace: Pace,
    stop: &AtomicBool,
    say: &(dyn Fn(Answer) + Sync),
) {
    // The keys refused outright, and those that lack the scope for one kind.
    let refused: Mutex<HashSet<usize>> = Mutex::default();
    let unable: Mutex<HashSet<(usize, Goods)>> = Mutex::default();
    let ask = |&(goods, id): &(Goods, u64), tried: &mut HashMap<usize, Failure>| {
        if lookup.keys.is_empty() {
            return Err(Failure::NeedsKey);
        }
        for (at, key) in lookup.keys.iter().enumerate() {
            let out = lock(&refused).contains(&at) || lock(&unable).contains(&(at, goods));
            if out || tried.contains_key(&at) {
                continue;
            }
            match catalog.details(lookup.experience, goods, id, &key.key) {
                Ok(details) => {
                    say(Answer::Came(goods, id, details));
                    return Ok(());
                }
                Err(Failure::KeyRefused) => drop(lock(&refused).insert(at)),
                Err(Failure::MissingScope) => drop(lock(&unable).insert((at, goods))),
                Err(failure) if failure.passes() => return Err(failure),
                Err(failure) => drop(tried.insert(at, failure)),
            }
        }
        // One that is not found by a key that may look says most.
        let said = tried.values().min_by_key(|failure| match failure {
            Failure::NotFound => 0,
            Failure::NotPermitted(_) => 1,
            _ => 2,
        });
        Err(match said {
            Some(failure) => failure.clone(),
            None if lock(&unable).iter().any(|(_, of)| *of == goods) => Failure::MissingScope,
            None => Failure::KeyRefused,
        })
    };
    run(
        lookup.sold.iter().copied().collect(),
        pace,
        stop,
        &Asking {
            started: &|&(goods, id)| say(Answer::Started(goods, id)),
            ask: &ask,
            ended: &|&(goods, id), result| {
                if let Err(why) = result {
                    say(Answer::Failed(goods, id, why));
                }
            },
            // A key may have the scope for passes and not for products.
            ends_run: &|failure| *failure != Failure::MissingScope && failure.is_of_all(),
        },
    );
}

/// Why one could not be looked up, for the developer.
pub fn why_not(goods: Goods, failure: &Failure) -> String {
    let scope = scope_of(goods);
    let what = match goods {
        Goods::Product => "product",
        Goods::Pass => "game pass",
        Goods::Subscription => "subscription",
    };
    match failure {
        Failure::KeyRefused => "every API key was refused: check that each has not expired and \
                                may be used from this address"
            .to_owned(),
        Failure::MissingScope => format!("no API key has the permission `{scope}`"),
        Failure::NotPermitted(_) => format!(
            "not permitted: give the API key the permission `{scope}` for this experience, and \
             check the experience's id"
        ),
        Failure::NotFound => format!("the experience has no {what} of this id"),
        other => other.to_string(),
    }
}
