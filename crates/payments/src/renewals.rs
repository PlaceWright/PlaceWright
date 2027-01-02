//! Looks after the subscriptions of a whole game, whether their players are here or not: asks
//! the provider when a renewal is due, writes each payment in the history of sales, and
//! cancels those of users who deleted their accounts.
//!
//! A game server does the same for the players it has, and sooner. Any number of both may be at
//! work: each record is claimed before its provider is asked, and written back at the version
//! it was claimed at.

use placewright_roles::{
    DataError, DataReply, DataRequest, DataResult, GameId, ListSubscriptions, Standing,
    Subscription, SubscriptionId, Tend, Version,
};

use crate::Teller;

mod all;

pub use all::{CancelledAll, Chargeable, Left};

const MINUTE_MS: u64 = 60 * 1000;
const HOUR_MS: u64 = 60 * MINUTE_MS;
const DAY_MS: u64 = 24 * HOUR_MS;

/// Who is asked about subscriptions, each by the name that their records have.
pub type Tellers = Vec<(&'static str, Box<dyn Teller>)>;

/// How long a record that was claimed is left alone by the others.
const CLAIMED_MS: u64 = 15 * MINUTE_MS;

/// How many records are read at once, and the most that are gone through in one turn.
const AT_ONCE: u32 = 50;
const MOST: usize = 2000;

/// The providers a game's subscriptions are paid through, and who asks them.
pub struct Renewals {
    game: GameId,
    tellers: Tellers,
}

/// What a turn has to say in the log.
#[derive(Default)]
struct Log {
    lines: Vec<String>,
    /// How many could not be asked after, and why the first could not.
    unknown: usize,
    why: String,
    /// Why the last that was asked after could not be, or is over.
    last: Option<String>,
}

impl Renewals {
    pub fn new(game: GameId, tellers: Tellers) -> Renewals {
        Renewals { game, tellers }
    }

    /// Goes through what is due, which takes as long as the providers and the store do. Gives
    /// what is worth saying in the log. What fails is tried again in a later turn.
    pub fn turn(
        &mut self,
        ask: &mut dyn FnMut(DataRequest) -> DataResult,
        now_ms: &dyn Fn() -> u64,
    ) -> Result<Vec<String>, DataError> {
        let mut log = Log::default();
        let mut count = 0;
        while count < MOST {
            let list = ListSubscriptions {
                game: self.game,
                user: None,
                due_ms: Some(now_ms()),
                limit: AT_ONCE,
            };
            let due = list.read(ask(list.request())?);
            let mut moved = false;
            for (id, record, version) in due {
                count += 1;
                match record {
                    Some(record) => {
                        moved |= self.tend(ask, now_ms, (id, record, version), &mut log)?;
                    }
                    None => log.lines.push(format!(
                        "the subscription {} of user {} cannot be read",
                        id.item, id.user
                    )),
                }
            }
            if !moved {
                break;
            }
        }
        if log.unknown > 0 {
            log.lines.push(format!(
                "{} subscriptions could not be asked after, and are again later: {}",
                log.unknown, log.why
            ));
        }
        Ok(log.lines)
    }

    /// Does what is due for one. Gives whether it is now due later.
    fn tend(
        &mut self,
        ask: &mut dyn FnMut(DataRequest) -> DataResult,
        now_ms: &dyn Fn() -> u64,
        (id, mut record, version): (SubscriptionId, Subscription, Version),
        log: &mut Log,
    ) -> Result<bool, DataError> {
        let now = now_ms();
        let claim = record.request_at(&id, Some(version), now, now + CLAIMED_MS);
        let version = match ask(claim) {
            Ok(DataReply::Stored(version, _)) => version,
            // Another has it.
            Ok(_) | Err(DataError::Conflict(_)) => return Ok(false),
            Err(error) => return Err(error),
        };
        let mut later = None;
        if record.is_test() {
            // Begun where the place was played from its file.
            later = Some(now + DAY_MS);
        } else if record.may_charge()
            || record.is_due(now)
            || record.payments.iter().any(|one| one.until_ms > now)
        {
            let what = record.owes();
            let tellers = self.tellers.iter_mut();
            let mut tellers = tellers.filter(|(name, _)| *name == record.through);
            let said = match tellers.next() {
                Some((_, teller)) => teller.tend(&id, &record, what, now),
                None => placewright_roles::Tended::Unknown(format!(
                    "there are no settings for `{}`, which it is paid through",
                    record.through
                )),
            };
            let was = record.clone();
            let why = record.take(&said, now);
            log.last = why.map(str::to_owned);
            if let Some(why) = why {
                let name = was.called();
                match (record == was, what) {
                    (true, Tend::Cancel) => log.lines.push(format!(
                        "the subscription {name} of user {} is to be cancelled and is not yet, so \
                         it may be charged for: {why}. It is tried again; or cancel it with the \
                         payment provider",
                        id.user
                    )),
                    (true, _) => {
                        log.unknown += 1;
                        if log.why.is_empty() {
                            log.why = why.to_owned();
                        }
                    }
                    (false, _) => log.lines.push(format!(
                        "the subscription {name} of user {} is over: {why}",
                        id.user
                    )),
                }
            } else if what == Tend::Cancel && !record.may_charge() {
                let name = record.called();
                log.lines.push(format!(
                    "the subscription {name} of user {} is cancelled",
                    id.user
                ));
            }
        } else if matches!(record.standing, Standing::Made | Standing::Pending) {
            // Nobody agreed in time.
            record.lose(now);
        }
        for line in record.sales(&id) {
            match ask(line.request(None)) {
                Err(DataError::Conflict(Some(there))) if line.over(&there) => {
                    ask(line.request(Some(there.version)))?;
                }
                Ok(_) | Err(DataError::Conflict(_)) => {}
                Err(error) => return Err(error),
            }
        }
        record.sales_written();
        let request = match later {
            _ if record.is_orphan && !record.may_charge() => Subscription::forget(&id),
            Some(later) => record.request_at(&id, Some(version), now, later),
            None => record.request(&id, Some(version), now),
        };
        match ask(request) {
            // Changed meanwhile by a server that has its player: it is still due then, and
            // what the provider said is said again.
            Ok(_) | Err(DataError::Conflict(_)) => Ok(true),
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use placewright_roles::{
        erase_user, read_time, Begun, Bill, Goods, ListSales, MemoryDataStore, Money, OrderId,
        Outcome, Sale, UserId,
    };

    mod all;

    use super::*;
    use crate::stand_in::{settings, StandIn};
    use crate::{provider, Till};

    const GAME: GameId = GameId(9);

    fn at(text: &str) -> u64 {
        read_time(&format!("{text}T10:00:00Z")).unwrap()
    }

    struct World {
        paypal: StandIn,
        store: Rc<RefCell<placewright_roles::conformance::Blocking<MemoryDataStore>>>,
        now: Cell<u64>,
    }

    impl World {
        fn new(now: &str) -> World {
            let store = placewright_roles::conformance::Blocking::new(MemoryDataStore::new());
            let world = World {
                paypal: StandIn::default(),
                store: Rc::new(RefCell::new(store)),
                now: Cell::new(0),
            };
            world.pass_to(now);
            world
        }

        fn pass_to(&self, day: &str) {
            self.now.set(at(day));
            self.paypal.pass_to(at(day));
        }

        fn ask(&self, request: DataRequest) -> DataResult {
            self.store.borrow_mut().ask(request)
        }

        fn till(&self) -> Till {
            Till::new(vec![(provider("paypal").unwrap(), settings())])
        }

        fn host(&self) -> Renewals {
            let till = self.till();
            Renewals::new(GAME, till.renewers(|_| Box::new(self.paypal.clone())))
        }

        fn turn(&self) -> Vec<String> {
            let mut host = self.host();
            let said = host.turn(&mut |request| self.ask(request), &|| self.now.get());
            said.unwrap()
        }

        /// A user who agreed, on a server that stopped before it had it begin.
        fn subscribe(&self, user: i64, unique: &str) -> SubscriptionId {
            let id = SubscriptionId {
                game: GAME,
                user,
                item: 7,
            };
            let amount = Money::new(499, "USD").unwrap();
            let mut tellers = self.till().renewers(|_| Box::new(self.paypal.clone()));
            let begun = tellers[0].1.begin(&Bill {
                through: "paypal".to_owned(),
                order: OrderId {
                    game: GAME,
                    user,
                    unique: unique.to_owned(),
                },
                goods: Goods::Subscription,
                item: 7,
                name: "Gold club".to_owned(),
                amount,
                back: None,
            });
            let Ok(Begun::Terms { payment, terms, .. }) = begun else {
                panic!("{begun:?}");
            };
            self.paypal.agree(&payment);
            let record = Subscription {
                unique: unique.to_owned(),
                name: "Gold club".to_owned(),
                through: "paypal".to_owned(),
                robux: 0,
                amount: Some(amount),
                place: 1,
                made_ms: self.now.get(),
                begun: Some(payment),
                terms: Some(terms),
                token: None,
                standing: Standing::Agreed,
                to_cancel: false,
                is_orphan: false,
                failed: false,
                was_paid: false,
                next_ms: None,
                lasts_ms: None,
                heard_ms: 0,
                seen_ms: 0,
                payments: Vec::new(),
            };
            self.ask(record.request_at(&id, None, self.now.get(), 0))
                .unwrap();
            id
        }

        fn record(&self, id: &SubscriptionId) -> Option<Subscription> {
            match self.ask(id.get()).unwrap() {
                DataReply::Got(entry) => SubscriptionId::found(entry.as_ref()).0,
                other => panic!("{other:?}"),
            }
        }

        fn sales(&self) -> Vec<Sale> {
            let list = ListSales {
                game: GAME,
                user: None,
                from_ms: None,
                until_ms: None,
                after: None,
                limit: 50,
                now_ms: self.now.get(),
            };
            list.read(self.ask(list.request()).unwrap())
        }
    }

    #[test]
    fn one_whose_player_is_away_is_renewed_and_written_down() {
        let world = World::new("2027-01-10");
        let id = world.subscribe(42, "ab");
        assert!(world.turn().is_empty());
        assert_eq!(world.sales().len(), 1);
        assert!(world.record(&id).unwrap().is_subscribed(world.now.get()));
        // Nothing is asked before something is due.
        let count = world.paypal.asked().len();
        world.turn();
        assert_eq!(world.paypal.asked().len(), count);
        for (day, months) in [("2027-02-11", 2), ("2027-06-20", 6)] {
            world.pass_to(day);
            world.turn();
            world.turn();
            assert_eq!(world.sales().len(), months, "{day}");
            assert!(world.record(&id).unwrap().is_renewing(world.now.get()));
        }
        // The last is given back, and then cancelled on PayPal's site.
        world.paypal.refund_last("I-1");
        world.paypal.cancel_there("I-1");
        world.pass_to("2027-06-22");
        world.turn();
        let sales = world.sales();
        assert_eq!(sales.len(), 6);
        let given = |sale: &&Sale| sale.outcome == Outcome::Given;
        assert_eq!(sales.iter().filter(given).count(), 5);
        assert!(sales
            .iter()
            .all(|sale| sale.amount == Money::new(499, "USD")));
        let record = world.record(&id).unwrap();
        assert!(record.is_free(world.now.get()));
        assert_eq!(record.ask_ms(world.now.get()), None);
    }

    #[test]
    fn two_at_once_ask_for_each_once() {
        let world = World::new("2027-01-10");
        world.subscribe(42, "ab");
        let list = ListSubscriptions {
            game: GAME,
            user: None,
            due_ms: Some(world.now.get()),
            limit: 9,
        };
        let one = list.read(world.ask(list.request()).unwrap()).remove(0);
        let (id, record, version) = one;
        let record = record.unwrap();
        let mut log = Log::default();
        let mut tend = || {
            let due = (id.clone(), record.clone(), version);
            let mut ask = |request| world.ask(request);
            let moved = world
                .host()
                .tend(&mut ask, &|| world.now.get(), due, &mut log);
            moved.unwrap()
        };
        assert_eq!((tend(), tend()), (true, false));
        assert_eq!(world.paypal.charged().len(), 1);
    }

    #[test]
    fn those_of_a_deleted_user_are_cancelled_before_they_are_forgotten() {
        let world = World::new("2027-01-10");
        let ids = [world.subscribe(42, "ab"), world.subscribe(43, "cd")];
        world.turn();
        let erase = || {
            let ask = |request| world.ask(request);
            erase_user(ask, GAME, UserId(42), &[], world.now.get()).unwrap()
        };
        // Told as left, since its player may still be charged.
        assert_eq!(erase(), 1);
        world.paypal.break_down(true);
        let said = world.turn();
        assert!(
            said[0].contains("I-1 of user 42 is to be cancelled"),
            "{said:?}"
        );
        assert!(world.record(&ids[0]).unwrap().to_cancel);
        world.paypal.break_down(false);
        world.pass_to("2027-01-11");
        assert!(world.turn()[0].contains("I-1 of user 42 is cancelled"));
        assert_eq!(world.record(&ids[0]), None);
        assert_eq!(erase(), 0);
        let stands = world.paypal.subscriptions().into_iter().map(|one| one.1);
        assert_eq!(stands.collect::<Vec<_>>(), ["CANCELLED", "ACTIVE"]);
        assert!(world.record(&ids[1]).unwrap().is_renewing(world.now.get()));
        assert_eq!(world.sales().len(), 2);
    }

    #[test]
    fn one_that_is_about_to_begin_as_its_user_is_deleted_is_not_forgotten() {
        let world = World::new("2027-01-10");
        let id = world.subscribe(42, "ab");
        let now = world.now.get();
        let version = || match world.ask(id.get()).unwrap() {
            DataReply::Got(entry) => entry.unwrap().version,
            other => panic!("{other:?}"),
        };
        let stands = |standing| {
            let mut record = world.record(&id).unwrap();
            record.standing = standing;
            let request = record.request(&id, Some(version()), now);
            world.ask(request).unwrap();
        };
        stands(Standing::Pending);
        // A server hears that the player agreed, just after the record was read.
        let mut is_agreed = false;
        let erased = erase_user(
            |request| {
                let is_write = matches!(&request, DataRequest::WriteIf { key, .. }
                    if key.store == placewright_roles::SUBSCRIPTIONS);
                if is_write && !std::mem::replace(&mut is_agreed, true) {
                    stands(Standing::Agreed);
                }
                world.ask(request)
            },
            GAME,
            UserId(42),
            &[],
            now,
        );
        assert!(matches!(erased, Err(DataError::Conflict(_))), "{erased:?}");
        assert_eq!(world.record(&id).unwrap().standing, Standing::Agreed);
        // Done again, it is kept until it is cancelled.
        let ask = |request| world.ask(request);
        assert_eq!(erase_user(ask, GAME, UserId(42), &[], now).unwrap(), 1);
        assert!(world.record(&id).unwrap().to_cancel);
        // One nobody agreed to goes at once.
        let other = world.subscribe(43, "cd");
        let mut record = world.record(&other).unwrap();
        record.standing = Standing::Pending;
        let DataReply::Got(Some(entry)) = world.ask(other.get()).unwrap() else {
            panic!("it is not there");
        };
        world
            .ask(record.request(&other, Some(entry.version), now))
            .unwrap();
        assert_eq!(erase_user(ask, GAME, UserId(43), &[], now).unwrap(), 0);
        assert_eq!(world.record(&other), None);
    }
}
