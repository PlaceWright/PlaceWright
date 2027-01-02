//! What becomes of a user who is deleted: the note that says every game's stores are still to
//! be erased of them, the ban that outlives their account, and which of a game's keys are
//! about a user.
//!
//! The design is in `.claude/docs/design/account-deletion.md`.

use crate::purchases::ledger::{orders_of, passes_of};
use crate::{
    Ban, DataError, DataKey, DataReply, DataRequest, DataResult, Forget, GameId, ListKeys,
    ListKeysOf, ListOrders, ListSubscriptions, Network, Outcome, Sale, Subscription, UserId,
    LEDGER,
};

/// How long a deleted user's number is kept after they were deleted, with how far each game's
/// stores are erased of them: 35 days.
pub const DELETION_KEPT_MS: u64 = 35 * DAY_MS;

/// The most deleted users given at once by [`UserAsk::Due`](crate::UserAsk::Due).
pub const MOST_DUE: u32 = 20;

const HOUR_MS: u64 = 60 * 60 * 1000;
const DAY_MS: u64 = 24 * HOUR_MS;

/// How long after each pass over the stores the next is made. A later pass finds what a
/// script wrote after the one before it: a save that was tried again, or one from a machine
/// that could not be reached.
const AGAIN_MS: [u64; 3] = [HOUR_MS, DAY_MS - HOUR_MS, 27 * DAY_MS];

/// How far one game is with erasing its stores of a deleted user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Erasure {
    pub user: UserId,
    /// When the user was deleted.
    pub asked_ms: u64,
    /// How many times the stores were gone through.
    pub passes: u32,
    /// When they are to be again; `None` once it is done.
    pub next_ms: Option<u64>,
    /// How many keys the last pass left whose text has the user's number in it, or that are
    /// about others too.
    pub left: u64,
}

impl Erasure {
    /// What to note once a pass has left `left` keys.
    pub fn done(&self, game: GameId, left: u64, now_ms: u64) -> Erased {
        let again = AGAIN_MS.get(self.passes as usize);
        Erased {
            game,
            user: self.user,
            passes: self.passes + 1,
            next_ms: again.map(|after| now_ms.saturating_add(*after)),
            left,
            now_ms,
        }
    }
}

/// A pass over a game's stores was made for a deleted user: see [`Erasure`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Erased {
    pub game: GameId,
    pub user: UserId,
    pub passes: u32,
    pub next_ms: Option<u64>,
    pub left: u64,
    pub now_ms: u64,
}

/// What is kept of the ban of a user who was deleted. The admin's note is not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptBan {
    pub until_ms: Option<u64>,
    pub told: String,
    pub made_ms: u64,
    pub address: Option<Network>,
}

impl KeptBan {
    pub fn of_ban(ban: &Ban) -> KeptBan {
        KeptBan {
            until_ms: ban.until_ms,
            told: ban.told.clone(),
            made_ms: ban.made_ms,
            address: ban.address,
        }
    }

    /// The ban again, of a user.
    pub fn of(self, user: UserId) -> Ban {
        Ban {
            user,
            until_ms: self.until_ms,
            told: self.told,
            note: NOTE.to_owned(),
            made_ms: self.made_ms,
            address: self.address,
        }
    }

    pub fn holds(&self, now_ms: u64) -> bool {
        self.until_ms.is_none_or(|until| until > now_ms)
    }

    /// Drops the network once the ban no longer holds for it.
    pub fn forget_address(&mut self, now_ms: u64) {
        let until = self.clone().of(UserId(0)).address_until_ms();
        self.address = self
            .address
            .filter(|_| until.is_some_and(|until| until > now_ms));
    }
}

/// The note of a ban that came back with a new account.
pub const NOTE: &str = "Banned before they deleted their account and came back.";

/// Stands for the user's number in a [`PlayerKeys`], as in the templates Roblox erases data
/// stores by.
pub const USER_ID: &str = "{UserId}";

/// The keys a game keeps about one user, as the developer or the packager wrote them down. Each
/// text may have [`USER_ID`] in it, and one of them has.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PlayerKeys {
    /// The name of the store, standard or ordered.
    pub store: String,
    pub scope: String,
    /// The key, or nothing for every key of the store in the scope.
    pub key: Option<String>,
}

impl PlayerKeys {
    /// The keys `key` of a store's usual scope.
    pub fn new(store: &str, key: &str) -> PlayerKeys {
        PlayerKeys {
            store: store.to_owned(),
            scope: "global".to_owned(),
            key: Some(key.to_owned()),
        }
    }

    /// Why it cannot be used, in words for the developer.
    pub fn check(&self) -> Result<(), String> {
        let key = self.key.as_deref();
        // The global data store has no name, and a scope of its own.
        let is_global = self.scope == "u";
        if (self.store.is_empty() && !is_global) || self.scope.is_empty() || key == Some("") {
            return Err("the store, the scope and the key may not be empty".to_owned());
        }
        let has = |text: &str| text.contains(USER_ID);
        if !has(&self.store) && !has(&self.scope) && !key.is_some_and(has) {
            return Err(format!("none of its texts has {USER_ID} in it"));
        }
        let mut texts = [&self.store, &self.scope].into_iter().chain(&self.key);
        if texts.any(|text| text.contains(char::is_control)) {
            return Err("it has a character that is no text".to_owned());
        }
        Ok(())
    }

    /// The requests that erase the keys of a user, from standard and ordered stores.
    pub fn requests(&self, game: GameId, user: UserId) -> [DataRequest; 2] {
        let of = |text: &str| text.replace(USER_ID, &user.0.to_string());
        [false, true].map(|ordered| {
            DataRequest::Forget(Forget {
                game,
                ordered,
                store: of(&self.store),
                scope: of(&self.scope),
                key: self.key.as_deref().map(of),
            })
        })
    }

    /// Whether a key is one of a user's.
    pub fn is_of(&self, key: &DataKey, user: UserId) -> bool {
        self.requests(key.game, user)
            .into_iter()
            .any(|request| match request {
                DataRequest::Forget(forget) => forget.takes(key),
                _ => false,
            })
    }

    /// The keys as one line of text, which [`read`](Self::read) reads.
    pub fn write(&self) -> String {
        let mut line = format!("{}\t{}", self.store, self.scope);
        if let Some(key) = &self.key {
            line.push('\t');
            line.push_str(key);
        }
        line
    }

    pub fn read(line: &str) -> Option<PlayerKeys> {
        let mut parts = line.splitn(3, '\t');
        let keys = PlayerKeys {
            store: parts.next()?.to_owned(),
            scope: parts.next()?.to_owned(),
            key: parts.next().map(str::to_owned),
        };
        keys.check().ok().map(|()| keys)
    }
}

/// How much is listed at once.
const AT_ONCE: u32 = 100;

/// What the history of sales says of an order that was paid, and is not given since its
/// player is no more.
pub const NOT_GIVEN: &str =
    "paid, and not given: the player deleted their account. Give the money back at the provider";

/// Erases one game's data store of a user who was deleted: what they ordered and own, the
/// `keys` that are about them, and every key whose user ids are theirs alone. What was sold
/// to them stays in the [history of sales](Sale), and an order that was paid and not given
/// comes into it. A subscription that may still be charged for is marked to be cancelled, and
/// its record goes once it is: see `placewright_payments::Renewals`. Gives how many keys are
/// left that may be about them, for the developer to look at, with those records among them.
/// `ask` asks the store and waits. What was erased when it fails stays so, and it may be done
/// again.
pub fn erase_user(
    mut ask: impl FnMut(DataRequest) -> DataResult,
    game: GameId,
    user: UserId,
    keys: &[PlayerKeys],
    now_ms: u64,
) -> Result<u64, DataError> {
    let list = ListOrders {
        game,
        user: Some(user.0),
        after: None,
        limit: AT_ONCE,
        now_ms,
    };
    loop {
        let orders = list.read(ask(list.request())?);
        for (id, order) in orders.iter().filter(|(_, order)| order.paid.is_some()) {
            let outcome = Outcome::Declined(NOT_GIVEN.to_owned());
            match ask(Sale::of(id, order, None, outcome, now_ms).request(None)) {
                // A pass before this one wrote it, or it was given after all.
                Ok(_) | Err(DataError::Conflict(_)) => {}
                Err(why) => return Err(why),
            }
        }
        for (id, _) in &orders {
            ask(Forget::key(id.key()))?;
        }
        if orders.len() < AT_ONCE as usize {
            break;
        }
    }
    // Marks of orders done with, orders that do not read, and passes.
    for (scope, prefix) in [orders_of(user.0), passes_of(user.0)] {
        let list = DataRequest::ListKeys(ListKeys {
            game,
            ordered: false,
            store: LEDGER.to_owned(),
            scope: Some(scope.to_owned()),
            prefix,
            after: None,
            limit: AT_ONCE,
            exclude_deleted: false,
            now_ms,
        });
        while let DataReply::Keys(found) = ask(list.clone())? {
            if found.is_empty() {
                break;
            }
            for key in found {
                ask(Forget::key(DataKey::new(game, LEDGER, scope, key)))?;
            }
        }
    }
    let subscribed = end_subscriptions(&mut ask, game, user, now_ms)?;
    for request in keys.iter().flat_map(|keys| keys.requests(game, user)) {
        ask(request)?;
    }
    ask(DataRequest::ForgetUser { game, user: user.0 })?;
    let mut list = ListKeysOf {
        game,
        user: user.0,
        after: None,
        limit: AT_ONCE,
        now_ms,
    };
    let mut left = subscribed;
    while let DataReply::Found(found) = ask(DataRequest::ListKeysOf(list.clone()))? {
        left += found.len() as u64;
        list.after = found.into_iter().next_back().map(|found| found.key);
        if list.after.is_none() || left >= MOST_LEFT {
            break;
        }
    }
    Ok(left)
}

/// Removes the records of a user's subscriptions, and has those that may still be charged for
/// cancelled. Gives how many those are.
fn end_subscriptions(
    ask: &mut impl FnMut(DataRequest) -> DataResult,
    game: GameId,
    user: UserId,
    now_ms: u64,
) -> Result<u64, DataError> {
    let list = ListSubscriptions {
        game,
        user: Some(user.0),
        due_ms: None,
        limit: MOST_LEFT as u32,
    };
    let mut left = 0;
    for (id, record, version) in list.read(ask(list.request())?) {
        // What may have been paid and is not in the history yet comes into it first.
        let goes_on =
            |one: &Subscription| !one.is_test() && (one.may_charge() || !one.sales(&id).is_empty());
        // Each write fails where a server changed the record meanwhile, and all of it is then
        // done again.
        if let Some(mut record) = record {
            let is_left = goes_on(&record);
            match is_left {
                true => record.to_cancel = true,
                // A server that was about to have it begun finds that it is over.
                false => record.lose(now_ms),
            }
            record.is_orphan = true;
            ask(record.request_at(&id, Some(version), now_ms, now_ms))?;
            if is_left {
                left += 1;
                continue;
            }
        }
        ask(Subscription::forget(&id))?;
    }
    Ok(left)
}

/// The most keys counted that are left.
const MOST_LEFT: u64 = 1000;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conformance::Blocking;
    use crate::{pass_key, Goods, ListSales, MemoryDataStore, Money, Order, OrderId, Write};

    #[test]
    fn keys_about_a_user_are_told_from_others() {
        let keys = PlayerKeys::new("coins", "Player_{UserId}");
        let key = |text: &str| DataKey::new(GameId(1), "coins", "global", text);
        assert!(keys.is_of(&key("Player_12"), UserId(12)));
        assert!(keys.is_of(&key("Player_12").ordered(), UserId(12)));
        assert!(!keys.is_of(&key("Player_123"), UserId(12)));
        let whole = PlayerKeys {
            store: "slots-{UserId}".to_owned(),
            scope: "global".to_owned(),
            key: None,
        };
        let slot = DataKey::new(GameId(1), "slots-12", "global", "b");
        assert!(whole.is_of(&slot, UserId(12)) && !whole.is_of(&slot, UserId(1)));
        for keys in [keys, whole] {
            assert_eq!(PlayerKeys::read(&keys.write()), Some(keys));
        }
        assert!(PlayerKeys::new("coins", "everyone").check().is_err());
        assert!(PlayerKeys::new("", "{UserId}").check().is_err());
        assert_eq!(PlayerKeys::read("coins\tglobal"), None);
    }

    #[test]
    fn the_stores_are_gone_through_four_times() {
        let mut erasure = Erasure {
            user: UserId(1),
            asked_ms: 0,
            passes: 0,
            next_ms: Some(0),
            left: 0,
        };
        let mut now_ms = 0;
        for passes in 1..=4 {
            let done = erasure.done(GameId(1), 0, now_ms);
            assert_eq!((done.passes, done.next_ms.is_none()), (passes, passes == 4));
            (erasure.passes, now_ms) = (done.passes, done.next_ms.unwrap_or(now_ms));
        }
        assert_eq!(now_ms, 28 * DAY_MS);
    }

    #[test]
    fn a_store_is_erased_of_a_user_and_of_no_one_else() {
        let mut store = Blocking::new(MemoryDataStore::new());
        let game = GameId(1);
        let now = 1_000_000;
        let at = |store: &str, key: &str| DataKey::new(game, store, "global", key);
        for user in [12, 123] {
            for key in [
                at("coins", &format!("Player_{user}")),
                at("best", &user.to_string()).ordered(),
                at("notes", &format!("about {user}")),
                pass_key(game, user, 5),
            ] {
                store.write(&key, Write::ranked("1", 1, now)).unwrap();
            }
            let owned = Write {
                user_ids: vec![user],
                ..Write::new("1", now)
            };
            store
                .write(&at("slots", &format!("s{}", user % 10)), owned)
                .unwrap();
            for (unique, paid) in [("made", None), ("paid", Some("9AB".to_owned()))] {
                let order = Order {
                    goods: Goods::Product,
                    item: 71,
                    robux: 300,
                    through: "paypal".to_owned(),
                    amount: Money::new(300, "USD"),
                    place: 1,
                    made_ms: 5,
                    begun: None,
                    token: None,
                    paid,
                };
                let id = OrderId {
                    game,
                    user,
                    unique: unique.to_owned(),
                };
                store
                    .write(&id.key(), Write::new(order.write(), now))
                    .unwrap();
            }
        }
        let keys = [
            PlayerKeys::new("coins", "Player_{UserId}"),
            PlayerKeys::new("best", "{UserId}"),
        ];
        let erase = |store: &mut Blocking<MemoryDataStore>, user| {
            erase_user(|ask| store.ask(ask), game, UserId(user), &keys, now).unwrap()
        };
        // The note is not known to be theirs, and is left for the developer to look at.
        assert_eq!(erase(&mut store, 12), 1);
        for key in [
            at("coins", "Player_12"),
            at("best", "12").ordered(),
            at("slots", "s2"),
            pass_key(game, 12, 5),
        ] {
            assert_eq!(store.get(&key).unwrap(), None, "{key:?}");
        }
        let orders = |user| ListOrders {
            game,
            user: Some(user),
            after: None,
            limit: 9,
            now_ms: now,
        };
        let mut kept = |user| {
            let reply = store.ask(orders(user).request()).unwrap();
            orders(user).read(reply).len()
        };
        assert_eq!((kept(12), kept(123)), (0, 2));
        let sales = ListSales {
            game,
            user: None,
            from_ms: None,
            until_ms: None,
            after: None,
            limit: 9,
            now_ms: now,
        };
        let sold = sales.read(store.ask(sales.request()).unwrap());
        assert_eq!(sold.len(), 1);
        assert_eq!((sold[0].id.user, sold[0].payment.as_deref()), (12, None));
        assert_eq!(sold[0].receipt.as_deref(), Some("9AB"));
        // Again, as after it was cut short.
        assert_eq!(erase(&mut store, 12), 1);
        for key in [at("coins", "Player_123"), pass_key(game, 123, 5)] {
            assert!(store.get(&key).unwrap().is_some());
        }
    }
}
