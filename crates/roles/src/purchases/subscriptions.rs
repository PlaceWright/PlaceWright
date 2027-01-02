//! The subscriptions of a game's players, as they are kept in the game's data store, and what
//! each comes to at a given time.
//!
//! There is one record for each user and each subscription, so that no two servers can begin
//! the same one twice. It is written before the provider is asked to begin anything, again
//! before the player is shown where to agree, again before the provider is told to take the
//! first payment, and again before it is told to stop. What the provider says is taken from
//! [`Told`], and only from there. The records are sorted by when the provider is to be asked
//! again, which is how those of players who are away are found.
//!
//! Nothing here waits, asks anyone or reads a clock: a game server and the thread that looks
//! after the subscriptions of a whole game both go by it.

use super::calendar::month_after;
use super::ledger::{Goods, OrderId, UNPAID_MS};
use super::money::Money;
use super::sales::{Outcome, Sale};
use crate::{DataKey, DataReply, DataRequest, Entry, GameId, ListKeys, Sorted, Version, Write};

/// The ordered store they are kept in. Its name is longer than a script may give one.
pub const SUBSCRIPTIONS: &str = "placewright: the subscriptions that players of this game have";

const SCOPE: &str = "subscriptions";

const MINUTE_MS: u64 = 60 * 1000;
const HOUR_MS: u64 = 60 * MINUTE_MS;
const DAY_MS: u64 = 24 * HOUR_MS;

/// How long benefits last after a month that is paid, while a provider that has not said the
/// renewal failed has not taken it yet: 3 days.
pub const GRACE_MS: u64 = 3 * DAY_MS;

/// What a subscription says it is paid through that a game played alone sells: the developer's
/// relay, which signs a receipt for it. Nobody else is there to ask, so what such a game believes
/// is that receipt, and its month is over when it ends.
pub const RELAY: &str = "relay";

/// How long the relay's word that a payment is still to come counts.
const FRESH_MS: u64 = HOUR_MS;

/// How much later than a month after a payment the next may be due and still be the next.
const SLACK_MS: u64 = 3 * DAY_MS;

/// The rank of a record nobody is to be asked about again: the last day of the year 9999.
const NEVER: u64 = 253_402_214_400_000;

/// The most payments a record keeps: more than a year of them, with those that failed.
const MOST_PAYMENTS: usize = 20;

/// What a refund is called in the history of sales.
const REFUNDED: &str = "refunded at the provider";
const FAILED: &str = "the payment did not go through";

/// What comes before the number in the id of a subscription.
const BEFORE: &str = "EXP-";

/// The id of a subscription as scripts and the project file have it: `EXP-11111111`.
pub fn subscription_text(item: i64) -> String {
    format!("{BEFORE}{item}")
}

/// The number of a subscription's id; `None` for what is no such id.
pub fn subscription_number(text: &str) -> Option<i64> {
    let digits = text.strip_prefix(BEFORE)?;
    let plain = !digits.starts_with('0') && digits.bytes().all(|byte| byte.is_ascii_digit());
    digits.parse().ok().filter(|_| plain)
}

/// Whose subscription to what.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SubscriptionId {
    pub game: GameId,
    pub user: i64,
    /// The number of the subscription's id.
    pub item: i64,
}

impl SubscriptionId {
    fn key(&self) -> DataKey {
        let key = format!("{}/{}", self.user, self.item);
        DataKey::new(self.game, SUBSCRIPTIONS, SCOPE, key).ordered()
    }

    fn of_key(game: GameId, key: &str) -> Option<SubscriptionId> {
        let (user, item) = key.split_once('/')?;
        Some(SubscriptionId {
            game,
            user: user.parse().ok()?,
            item: item.parse().ok()?,
        })
    }

    /// The request for its record, whose answer [`found`](Self::found) reads.
    pub fn get(&self) -> DataRequest {
        DataRequest::Get(self.key())
    }

    /// The request for whose subscriptions to what there are, whose answer
    /// [`listed`](Self::listed) reads. They come in an order that does not change, so that
    /// asking again after the last of them misses none that was there before.
    pub fn list(
        game: GameId,
        after: Option<&SubscriptionId>,
        limit: u32,
        now_ms: u64,
    ) -> DataRequest {
        DataRequest::ListKeys(ListKeys {
            game,
            ordered: true,
            store: SUBSCRIPTIONS.to_owned(),
            scope: Some(SCOPE.to_owned()),
            prefix: String::new(),
            after: after.map(|id| id.key().key),
            limit,
            exclude_deleted: true,
            now_ms,
        })
    }

    pub fn listed(game: GameId, reply: DataReply) -> Vec<SubscriptionId> {
        let DataReply::Keys(keys) = reply else {
            return Vec::new();
        };
        let ids = keys.iter().map(|key| SubscriptionId::of_key(game, key));
        ids.flatten().collect()
    }

    /// The record in an answer, with the version it is at. One that does not read is as none,
    /// with a version to write over.
    pub fn found(entry: Option<&Entry>) -> (Option<Subscription>, Option<Version>) {
        let read = entry.and_then(|entry| Subscription::read(&entry.value));
        (read, entry.map(|entry| entry.version))
    }
}

/// How far a subscription has come, as far as this game's servers know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// It is written down, and its player was not shown where to agree.
    Made,
    /// Its player may agree, on the provider's page. Nothing can be charged.
    Pending,
    /// Its player has agreed, and the provider is told to begin: it may have taken money.
    Agreed,
    /// The provider renews it each month.
    Active,
    /// The provider has stopped renewing it, and has not ended it.
    Suspended,
    /// It was cancelled, and is not renewed.
    Cancelled,
    /// It is over at the provider, or never began.
    Over,
}

impl Standing {
    const ALL: [(Standing, &'static str); 7] = [
        (Standing::Made, "made"),
        (Standing::Pending, "pending"),
        (Standing::Agreed, "agreed"),
        (Standing::Active, "active"),
        (Standing::Suspended, "suspended"),
        (Standing::Cancelled, "cancelled"),
        (Standing::Over, "over"),
    ];

    fn name(self) -> &'static str {
        let found = Standing::ALL.iter().find(|(one, _)| *one == self);
        found.map_or("", |(_, name)| name)
    }

    fn named(name: &str) -> Option<Standing> {
        let found = Standing::ALL.iter().find(|(_, known)| *known == name);
        found.map(|(one, _)| *one)
    }
}

/// What became of one payment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Went {
    Paid,
    /// All of it was given back.
    Refunded,
    /// It was tried, and nothing was taken.
    Failed,
}

/// A payment, as a provider says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    /// The provider's name for it.
    pub receipt: String,
    pub at_ms: u64,
    /// `None` from a store that asks its own price.
    pub amount: Option<Money>,
    pub went: Went,
}

/// What a provider says of a subscription.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    pub stands: Stands,
    /// When it is next to be paid, if it is.
    pub next_ms: Option<u64>,
    /// Until when the player has it, from a provider that says so itself: also while it tries a
    /// payment again that failed, and never after it has taken the subscription back. `None`
    /// where each payment is for the month after it.
    pub until_ms: Option<u64>,
    /// Whether the last payment that was due could not be taken, and none was since.
    pub failed: bool,
    /// Whether nobody pays real money for it.
    pub is_test: bool,
    /// The payments of it, of half a year at the least.
    pub payments: Vec<Taken>,
    /// From one that signs what it says, for a game that has nobody to ask later.
    pub proof: Option<Proof>,
}

/// What a provider said of a subscription, signed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proof {
    pub receipt: String,
    /// When it was said, by the clock of who signed it.
    pub said_ms: u64,
}

/// How a subscription stands at its provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    /// The player has not agreed, and still may.
    Waiting,
    /// The player has agreed, and nothing is taken before the provider is told to begin.
    Agreed,
    Active,
    Suspended,
    Cancelled,
    Over,
}

/// What a provider is asked for a subscription.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tend {
    /// How it stands.
    Look,
    /// To take the first payment, and then one each month, now that the player has agreed.
    Begin,
    /// To take no more payments. One that has not begun yet is left as it is, and is never to
    /// begin.
    Cancel,
}

/// The provider's answer to a [`Tend`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tended {
    /// This is how it stands, after what was asked was done.
    Told(Told),
    /// It is not the one this record began, or the provider has none such, and nothing will
    /// be taken for it: why, for the log.
    Gone(String),
    /// The provider could not be asked now, or did not do it: why, for the log.
    Unknown(String),
}

/// A payment that is kept in a record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Payment {
    pub receipt: String,
    /// The month it is for.
    pub from_ms: u64,
    pub until_ms: u64,
    pub amount: Option<Money>,
    pub went: Went,
    /// Whether the history of sales has it so.
    pub is_written: bool,
}

/// How a subscription stands for its player, as `SubscriptionState` has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renewal {
    Never,
    WillRenew,
    WillNotRenew,
    /// A month is over, and the payment for the next is not through yet.
    Pending,
    Expired(Expiry),
}

/// Why a subscription has ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expiry {
    Cancelled,
    Refunded,
    Lapsed,
}

/// A user's subscription, or what there was of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subscription {
    /// The last part of the id of the order it was begun with: another for each time the user
    /// subscribes.
    pub unique: String,
    /// What it was called then, for a game that no longer lists it.
    pub name: String,
    /// The provider, by its name.
    pub through: String,
    pub robux: u64,
    /// What is paid each month; `None` where the store of the player's device asks its own
    /// price.
    pub amount: Option<Money>,
    pub place: u64,
    pub made_ms: u64,
    /// The provider's name for it, and for the terms it was begun on.
    pub begun: Option<String>,
    pub terms: Option<String>,
    /// What the player's device handed in for it, or the last receipt of a [`RELAY`].
    pub token: Option<String>,
    pub standing: Standing,
    /// Whether the provider is to be told to stop, until it has been.
    pub to_cancel: bool,
    /// Whether its user is no more, so that it is removed once nothing is charged for it.
    pub is_orphan: bool,
    /// Whether the last payment that was due could not be taken.
    pub failed: bool,
    /// Whether any payment was ever taken since it was begun.
    pub was_paid: bool,
    pub next_ms: Option<u64>,
    /// [`Told::until_ms`], as it was last said.
    pub lasts_ms: Option<u64>,
    /// When the provider last answered.
    pub heard_ms: u64,
    /// For one that is paid through a [`RELAY`], the latest time that is known to have been: the
    /// clock of the player's machine may be set back. Nothing for others.
    pub seen_ms: u64,
    /// The oldest first. Those of when the user subscribed before are kept too.
    pub payments: Vec<Payment>,
}

impl Subscription {
    // ----- What the provider says -----

    /// Takes in what the provider says now.
    pub fn hear(&mut self, told: &Told, now_ms: u64) {
        self.heard_ms = now_ms;
        self.failed = told.failed;
        self.lasts_ms = told.until_ms;
        if let Some(proof) = &told.proof {
            self.token = Some(proof.receipt.clone());
            self.seen_ms = proof.said_ms;
        }
        self.next_ms = told.next_ms.filter(|_| told.stands == Stands::Active);
        self.standing = match (told.stands, self.standing) {
            (Stands::Waiting, Standing::Made) => Standing::Pending,
            // Another server may be having it begin at this moment, so one that is to be
            // cancelled is given up only once the player's word is too old for that.
            (Stands::Waiting | Stands::Agreed, Standing::Agreed)
                if self.to_cancel && now_ms > self.made_ms + UNPAID_MS =>
            {
                Standing::Over
            }
            (Stands::Waiting | Stands::Agreed, Standing::Agreed) => Standing::Agreed,
            (Stands::Waiting | Stands::Agreed, _) => Standing::Pending,
            (Stands::Active, _) => Standing::Active,
            (Stands::Suspended, _) => Standing::Suspended,
            (Stands::Cancelled, _) => Standing::Cancelled,
            (Stands::Over, _) => Standing::Over,
        };
        if matches!(self.standing, Standing::Cancelled | Standing::Over) {
            self.to_cancel = false;
        }
        for taken in &told.payments {
            self.was_paid |= taken.went != Went::Failed;
            let mut payments = self.payments.iter_mut();
            match payments.find(|one| one.receipt == taken.receipt) {
                Some(known) if known.went == taken.went => {}
                // What was given back stays so, whatever an answer that was late says.
                Some(known) if known.went == Went::Refunded => {}
                Some(known) => {
                    known.went = taken.went;
                    known.is_written = false;
                }
                None => self.payments.push(Payment {
                    receipt: taken.receipt.clone(),
                    from_ms: taken.at_ms,
                    until_ms: month_after(taken.at_ms),
                    amount: taken.amount,
                    went: taken.went,
                    is_written: false,
                }),
            }
        }
        self.payments.sort_by_key(|payment| payment.from_ms);
        let more = self.payments.len().saturating_sub(MOST_PAYMENTS);
        self.payments.drain(..more);
        if let (Some(next), false) = (self.next_ms, self.failed) {
            let mut payments = self.payments.iter_mut().rev();
            if let Some(last) = payments.find(|one| one.went == Went::Paid) {
                let latest = month_after(last.from_ms) + SLACK_MS;
                if next > last.from_ms && next <= latest {
                    last.until_ms = next;
                }
            }
        }
    }

    /// Takes in an answer of the provider's. Gives why, for the log, where it is not how the
    /// subscription stands. One whose first payment was refused is then to be cancelled.
    pub fn take<'a>(&mut self, said: &'a Tended, now_ms: u64) -> Option<&'a str> {
        match said {
            Tended::Told(told) => {
                self.hear(told, now_ms);
                self.to_cancel |= self.is_refused();
                None
            }
            Tended::Gone(why) => {
                self.lose(now_ms);
                Some(why)
            }
            Tended::Unknown(why) => Some(why),
        }
    }

    /// Takes in that the provider has no such subscription, or that it is of something else:
    /// nothing is charged for it. What is paid stays.
    pub fn lose(&mut self, now_ms: u64) {
        self.heard_ms = now_ms;
        self.next_ms = None;
        self.to_cancel = false;
        self.standing = Standing::Over;
    }

    // ----- In a game played alone -----

    /// Whether it is paid through a [`RELAY`], in a game played alone.
    pub fn is_by_relay(&self) -> bool {
        self.through == RELAY
    }

    /// The time it goes by: never earlier than one that is known to have been.
    fn time(&self, now_ms: u64) -> u64 {
        now_ms.max(self.seen_ms)
    }

    /// Takes in until when its receipt says it is paid, before what was kept is gone by:
    /// nothing lasts longer. With none that is good, nothing of it is believed and its
    /// provider is asked anew.
    pub fn believe(&mut self, until_ms: Option<u64>) {
        let least = self.made_ms;
        match until_ms {
            Some(until) => {
                let paid = self
                    .payments
                    .iter_mut()
                    .filter(|one| one.went == Went::Paid);
                let long = paid.filter(|one| one.until_ms > until.max(least));
                long.for_each(|one| one.until_ms = until.max(least));
            }
            None => {
                let before = self.payments.len();
                self.payments.retain(|one| one.until_ms <= least);
                if self.payments.len() < before {
                    self.heard_ms = 0;
                }
            }
        }
    }

    /// Notes that what is paid is over, so that it stays over when the clock is set back.
    /// Gives whether that is new, and so is to be written.
    pub fn note_end(&mut self, now_ms: u64) -> bool {
        let is_over = |until: u64| now_ms >= until && self.seen_ms < until;
        let is_new = self.is_by_relay() && self.paid_until_ms().is_some_and(is_over);
        if is_new {
            self.seen_ms = now_ms;
        }
        is_new
    }

    /// Whether the month is over and the relay has not said that the next is paid, nor that it
    /// is not.
    pub fn is_unheard(&self, now_ms: u64) -> bool {
        let goes_on = self.standing == Standing::Active && !self.failed && self.was_paid;
        let is_paid = self.last_went() == Some(Went::Paid);
        self.is_by_relay() && goes_on && is_paid && !self.is_subscribed(now_ms)
    }

    /// Whether the clock here was far ahead of the relay's when that last answered.
    pub fn is_clock_ahead(&self) -> bool {
        self.is_by_relay() && self.seen_ms > 0 && self.heard_ms > self.seen_ms + DAY_MS
    }

    // ----- What it comes to -----

    /// Until when it is paid: nothing, for one that never was or whose money was given back.
    pub fn paid_until_ms(&self) -> Option<u64> {
        if let Some(lasts) = self.lasts_ms {
            return (self.last_went() == Some(Went::Paid)).then_some(lasts);
        }
        let paid = self.payments.iter().filter(|one| one.went == Went::Paid);
        paid.map(|one| one.until_ms).max()
    }

    /// The payments of one that is over, for the record of the next: nothing of them is left,
    /// though it ended before its month did.
    pub fn payments_before(mut self, now_ms: u64) -> Vec<Payment> {
        for one in &mut self.payments {
            one.until_ms = one.until_ms.min(now_ms);
        }
        self.payments
    }

    /// What became of the last payment that was taken.
    fn last_went(&self) -> Option<Went> {
        let taken = self.payments.iter().rev();
        taken.map(|one| one.went).find(|went| *went != Went::Failed)
    }

    /// What is paid each month, as far as is known: what was last paid, where the store of the
    /// player's device asked its own price.
    pub fn price(&self) -> Option<Money> {
        let paid = || self.payments.iter().rev().find_map(|one| one.amount);
        self.amount.or_else(paid)
    }

    /// What the provider calls it, for the log: its last payment, where it has no name of its
    /// own.
    pub fn called(&self) -> &str {
        let last = self.payments.last().map(|one| one.receipt.as_str());
        self.begun.as_deref().or(last).unwrap_or("none")
    }

    /// Takes in what the store of the player's device gave for it: they have paid there, as
    /// far as their device says, and the provider is to be asked.
    pub fn hand_in(&mut self, token: String) {
        self.token = Some(token);
        self.standing = Standing::Agreed;
        self.to_cancel = false;
    }

    /// Until when the user has it or had it: what is paid, or what was before it was given
    /// back.
    pub fn until_ms(&self) -> Option<u64> {
        let taken = self.payments.iter().filter(|one| one.went != Went::Failed);
        let last = taken.map(|one| one.until_ms).max();
        self.paid_until_ms().or(last)
    }

    /// Whether it goes on after what is paid.
    pub fn is_renewing(&self, now_ms: u64) -> bool {
        self.standing == Standing::Active && !self.to_cancel && self.is_subscribed(now_ms)
    }

    /// Whether the user has what it is for.
    pub fn is_subscribed(&self, now_ms: u64) -> bool {
        let Some(until) = self.paid_until_ms() else {
            return false;
        };
        let clock_ms = now_ms;
        let now_ms = self.time(now_ms);
        if now_ms < until {
            return true;
        }
        let goes_on = self.standing == Standing::Active
            && !self.failed
            && !self.to_cancel
            && self.was_paid
            && self.last_went() == Some(Went::Paid);
        if self.is_by_relay() {
            // Nobody but the relay can say that the next payment is only late.
            let is_late = self.heard_ms >= until && now_ms < until + GRACE_MS;
            let fresh = self.heard_ms..self.heard_ms + FRESH_MS;
            return goes_on && is_late && fresh.contains(&clock_ms);
        }
        // A provider that was not reached since may well have been paid: nobody loses what they
        // pay for over that.
        goes_on && (self.heard_ms < until || now_ms < until + GRACE_MS)
    }

    pub fn renewal(&self, now_ms: u64) -> Renewal {
        let Some(last) = self.last_went() else {
            return Renewal::Never;
        };
        let time = self.time(now_ms);
        let is_paid = self.paid_until_ms().is_some_and(|until| time < until);
        match (self.is_subscribed(now_ms), self.is_renewing(now_ms)) {
            // One that failed is tried again, and the provider lets it last meanwhile.
            (true, true) if is_paid && !self.failed => Renewal::WillRenew,
            (true, true) => Renewal::Pending,
            (true, false) => Renewal::WillNotRenew,
            (false, _) if last == Went::Refunded => Renewal::Expired(Expiry::Refunded),
            (false, _) if self.to_cancel || self.standing == Standing::Cancelled => {
                Renewal::Expired(Expiry::Cancelled)
            }
            (false, _) => Renewal::Expired(Expiry::Lapsed),
        }
    }

    /// Whether the provider may charge the user for it, now or later.
    pub fn may_charge(&self) -> bool {
        use Standing::{Active, Agreed, Suspended};
        matches!(self.standing, Agreed | Active | Suspended)
    }

    /// Whether the user may begin it anew: nothing can be charged for this one, and nothing of
    /// it is left.
    pub fn is_free(&self, now_ms: u64) -> bool {
        !self.may_charge() && !self.is_subscribed(now_ms)
    }

    /// Whether the first payment of it was refused, so that it is to be cancelled and not
    /// tried again behind the player's back.
    pub fn is_refused(&self) -> bool {
        let tried = self.standing == Standing::Suspended || self.failed;
        self.may_charge() && !self.was_paid && tried
    }

    /// Whether it is paid in the store of the player's device.
    pub fn is_in_store(&self) -> bool {
        self.amount.is_none()
    }

    /// Whether nobody was ever charged for it.
    pub fn is_test(&self) -> bool {
        self.through == "test"
    }

    /// What the provider is to be told when it is next asked.
    pub fn owes(&self) -> Tend {
        match self.standing {
            _ if self.to_cancel && self.may_charge() => Tend::Cancel,
            // Whether it did begin is asked along with it.
            Standing::Agreed => Tend::Begin,
            _ => Tend::Look,
        }
    }

    /// Whether the month that is paid is over, and the provider has not been asked since.
    pub fn is_due(&self, now_ms: u64) -> bool {
        let until = self.paid_until_ms();
        let now_ms = self.time(now_ms);
        let is_over = until.is_some_and(|until| now_ms >= until && self.heard_ms < until);
        // Where the store of the player's device says how long it lasts, it also lets the player
        // take back that they cancelled.
        let may_go_on = self.standing == Standing::Cancelled && self.lasts_ms.is_some();
        is_over && (self.standing == Standing::Active || may_go_on)
    }

    /// When the provider is to be asked next, whether its player is here or not; `None` once
    /// there is nothing more to hear. One whose player has not agreed is not asked after: it
    /// is removed at the time given.
    pub fn ask_ms(&self, now_ms: u64) -> Option<u64> {
        let until = self.paid_until_ms().unwrap_or(0);
        if self.payments.iter().any(|one| !one.is_written) && !self.is_test() {
            return Some(now_ms + MINUTE_MS);
        }
        match self.standing {
            Standing::Made | Standing::Pending => Some(self.made_ms + UNPAID_MS),
            _ if self.to_cancel && self.may_charge() => Some(now_ms + 10 * MINUTE_MS),
            // Its player may be paying in a shop, which takes them days.
            Standing::Agreed if now_ms > self.made_ms + HOUR_MS => Some(now_ms + 15 * MINUTE_MS),
            Standing::Agreed => Some(now_ms + MINUTE_MS),
            Standing::Active if now_ms < until => {
                Some((until + 15 * MINUTE_MS).min(now_ms + DAY_MS))
            }
            Standing::Active if now_ms < until + 3 * HOUR_MS => Some(now_ms + 15 * MINUTE_MS),
            Standing::Active => Some(now_ms + 6 * HOUR_MS),
            // The player may have it go on at any time, in the store of their device.
            Standing::Suspended if self.lasts_ms.is_some() => Some(now_ms + DAY_MS),
            Standing::Suspended => Some(now_ms + 7 * DAY_MS),
            _ if now_ms < until && self.lasts_ms.is_some() => {
                Some((until + 15 * MINUTE_MS).min(now_ms + DAY_MS))
            }
            _ if self.is_due(now_ms) => Some(now_ms + 15 * MINUTE_MS),
            // It may still be given back.
            _ if now_ms < until => Some(now_ms + DAY_MS),
            _ => None,
        }
    }

    // ----- The history of sales -----

    /// The lines of the payments that the history does not have yet: none for a test, which is
    /// no sale.
    pub fn sales(&self, id: &SubscriptionId) -> Vec<Sale> {
        if self.is_test() {
            return Vec::new();
        }
        let fresh = self.payments.iter().filter(|one| !one.is_written);
        let line = |payment: &Payment| {
            let plain = payment.receipt.chars().filter(char::is_ascii_alphanumeric);
            Sale {
                // By the payment, so that whoever writes it writes the same line.
                id: OrderId {
                    game: id.game,
                    user: id.user,
                    unique: plain.take(64).collect(),
                },
                goods: Goods::Subscription,
                item: id.item,
                name: Some(self.name.clone()),
                robux: self.robux,
                amount: payment.amount.or(self.amount),
                through: self.through.clone(),
                payment: self.begun.clone(),
                receipt: Some(payment.receipt.clone()),
                place: self.place,
                ordered_ms: self.made_ms,
                done_ms: payment.from_ms,
                outcome: match payment.went {
                    Went::Paid => Outcome::Given,
                    Went::Refunded => Outcome::Declined(REFUNDED.to_owned()),
                    Went::Failed => Outcome::Declined(FAILED.to_owned()),
                },
            }
        };
        fresh.map(line).collect()
    }

    /// Notes that the history has the lines [`sales`](Self::sales) gave.
    pub fn sales_written(&mut self) {
        self.payments
            .iter_mut()
            .for_each(|one| one.is_written = true);
    }

    // ----- How it is kept -----

    /// The request that writes the record over the version it was read at, or a new one.
    pub fn request(
        &self,
        id: &SubscriptionId,
        expected: Option<Version>,
        now_ms: u64,
    ) -> DataRequest {
        let rank = self.ask_ms(now_ms).unwrap_or(NEVER);
        self.request_at(id, expected, now_ms, rank)
    }

    /// The same, for the provider to be asked at a given time.
    pub fn request_at(
        &self,
        id: &SubscriptionId,
        expected: Option<Version>,
        now_ms: u64,
        ask_ms: u64,
    ) -> DataRequest {
        DataRequest::WriteIf {
            key: id.key(),
            expected,
            write: Write {
                user_ids: if self.is_orphan {
                    Vec::new()
                } else {
                    vec![id.user]
                },
                ..Write::ranked(self.write(), ask_ms.min(NEVER) as i64, now_ms)
            },
        }
    }

    /// The request that removes a record for good.
    pub fn forget(id: &SubscriptionId) -> DataRequest {
        crate::Forget::key(id.key())
    }

    fn write(&self) -> Vec<u8> {
        let plain = |text: &str| text.replace(char::is_control, " ");
        let named = |name: &Option<String>| name.as_deref().map(plain).unwrap_or_default();
        let flag = |flag: bool| if flag { "1" } else { "0" }.to_owned();
        let money = |amount: Option<Money>| {
            [
                amount.map_or(0, |amount| amount.parts).to_string(),
                amount.map_or("", |amount| amount.currency()).to_owned(),
            ]
        };
        let [parts, currency] = money(self.amount);
        let fields = [
            "1".to_owned(),
            plain(&self.unique),
            plain(&self.name),
            plain(&self.through),
            self.robux.to_string(),
            parts,
            currency,
            self.place.to_string(),
            self.made_ms.to_string(),
            named(&self.begun),
            named(&self.terms),
            named(&self.token),
            self.standing.name().to_owned(),
            flag(self.to_cancel),
            flag(self.is_orphan),
            flag(self.failed),
            flag(self.was_paid),
            self.next_ms.unwrap_or(0).to_string(),
            self.heard_ms.to_string(),
            self.lasts_ms.map_or_else(String::new, |ms| ms.to_string()),
            self.seen_ms.to_string(),
        ];
        let mut text = fields.join("\t");
        for payment in &self.payments {
            let [parts, currency] = money(payment.amount);
            let went = match payment.went {
                Went::Paid => "paid",
                Went::Refunded => "refunded",
                Went::Failed => "failed",
            };
            let fields = [
                plain(&payment.receipt),
                payment.from_ms.to_string(),
                payment.until_ms.to_string(),
                parts,
                currency,
                went.to_owned(),
                flag(payment.is_written),
            ];
            text.push('\n');
            text.push_str(&fields.join("\t"));
        }
        text.into_bytes()
    }

    fn read(bytes: &[u8]) -> Option<Subscription> {
        let mut lines = std::str::from_utf8(bytes).ok()?.split('\n');
        let mut parts = lines.next()?.split('\t');
        let mut next = || parts.next();
        if next()? != "1" {
            return None;
        }
        let named = |name: &str| (!name.is_empty()).then(|| name.to_owned());
        let money = |parts: &str, currency: &str| match currency {
            "" => Some(None),
            currency => Some(Some(Money::new(parts.parse().ok()?, currency)?)),
        };
        Some(Subscription {
            unique: next()?.to_owned(),
            name: next()?.to_owned(),
            through: next()?.to_owned(),
            robux: next()?.parse().ok()?,
            amount: money(next()?, next()?)?,
            place: next()?.parse().ok()?,
            made_ms: next()?.parse().ok()?,
            begun: named(next()?),
            terms: named(next()?),
            token: named(next()?),
            standing: Standing::named(next()?)?,
            to_cancel: next()? == "1",
            is_orphan: next()? == "1",
            failed: next()? == "1",
            was_paid: next()? == "1",
            next_ms: Some(next()?.parse().ok()?).filter(|next| *next > 0),
            heard_ms: next()?.parse().ok()?,
            lasts_ms: next().and_then(|lasts| lasts.parse().ok()),
            seen_ms: next().and_then(|seen| seen.parse().ok()).unwrap_or(0),
            payments: lines
                .map(|line| {
                    let mut parts = line.split('\t');
                    let mut next = || parts.next();
                    Some(Payment {
                        receipt: next()?.to_owned(),
                        from_ms: next()?.parse().ok()?,
                        until_ms: next()?.parse().ok()?,
                        amount: money(next()?, next()?)?,
                        went: match next()? {
                            "paid" => Went::Paid,
                            "refunded" => Went::Refunded,
                            "failed" => Went::Failed,
                            _ => return None,
                        },
                        is_written: next()? == "1",
                    })
                })
                .collect::<Option<_>>()?,
        })
    }
}

/// Which records to list, those that are to be asked about first coming first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListSubscriptions {
    pub game: GameId,
    /// Only those of this user.
    pub user: Option<i64>,
    /// Only those whose provider is to be asked by this time.
    pub due_ms: Option<u64>,
    pub limit: u32,
}

impl ListSubscriptions {
    /// The request, whose answer [`read`](Self::read) reads.
    pub fn request(&self) -> DataRequest {
        DataRequest::SortedEntries(Sorted {
            game: self.game,
            store: SUBSCRIPTIONS.to_owned(),
            scope: SCOPE.to_owned(),
            prefix: self
                .user
                .map_or_else(String::new, |user| format!("{user}/")),
            ascending: true,
            min: None,
            max: self.due_ms.map(|due| due.min(NEVER - 1) as i64),
            after: None,
            limit: self.limit,
        })
    }

    /// Each record in the answer, with the version it is at. One that does not read is given as
    /// none.
    pub fn read(&self, reply: DataReply) -> Vec<(SubscriptionId, Option<Subscription>, Version)> {
        let DataReply::Entries(entries) = reply else {
            return Vec::new();
        };
        let entries = entries.into_iter();
        entries
            .filter_map(|(key, entry)| {
                let id = SubscriptionId::of_key(self.game, &key)?;
                let record = Subscription::read(&entry.value);
                Some((id, record, entry.version))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{is_engines, read_time};

    fn at(text: &str) -> u64 {
        read_time(&format!("{text}:00Z")).unwrap()
    }

    fn record() -> Subscription {
        Subscription {
            unique: "ab".to_owned(),
            name: "Gold club".to_owned(),
            through: "paypal".to_owned(),
            robux: 0,
            amount: Money::new(499, "USD"),
            place: 1,
            made_ms: at("2027-01-31T10:00"),
            begun: Some("I-1".to_owned()),
            terms: Some("P-1".to_owned()),
            token: None,
            standing: Standing::Pending,
            to_cancel: false,
            is_orphan: false,
            failed: false,
            was_paid: false,
            next_ms: None,
            lasts_ms: None,
            heard_ms: 0,
            seen_ms: 0,
            payments: Vec::new(),
        }
    }

    fn taken(receipt: &str, at_ms: u64, went: Went) -> Taken {
        Taken {
            receipt: receipt.to_owned(),
            at_ms,
            amount: Money::new(499, "USD"),
            went,
        }
    }

    fn told(stands: Stands, next_ms: Option<u64>, payments: Vec<Taken>) -> Told {
        Told {
            stands,
            next_ms,
            until_ms: None,
            failed: false,
            is_test: false,
            payments,
            proof: None,
        }
    }

    /// One that was paid on the last day of January.
    fn paid() -> Subscription {
        let mut record = record();
        let first = taken("T-1", at("2027-01-31T10:05"), Went::Paid);
        let next = Some(at("2027-02-28T10:00"));
        let now = at("2027-01-31T10:06");
        record.hear(&told(Stands::Active, next, vec![first]), now);
        record
    }

    #[test]
    fn an_id_is_read_as_it_is_written() {
        assert_eq!(subscription_text(11_111_111), "EXP-11111111");
        assert_eq!(subscription_number("EXP-11111111"), Some(11_111_111));
        for wrong in [
            "", "EXP-", "EXP-01", "EXP-1a", "exp-1", "1", "EXP--1", "EXP-+1",
        ] {
            assert_eq!(subscription_number(wrong), None, "{wrong}");
        }
        assert!(is_engines(SUBSCRIPTIONS));
    }

    #[test]
    fn a_record_is_read_as_it_was_written() {
        for mut one in [record(), paid()] {
            assert_eq!(Subscription::read(&one.write()).as_ref(), Some(&one));
            one.amount = None;
            one.token = Some("a.token".to_owned());
            one.lasts_ms = Some(at("2027-02-28T10:00"));
            one.to_cancel = true;
            one.is_orphan = true;
            assert_eq!(Subscription::read(&one.write()), Some(one));
        }
        for wrong in ["", "1\tab", "2\tab"] {
            assert_eq!(Subscription::read(wrong.as_bytes()), None);
        }
    }

    #[test]
    fn nothing_is_had_before_it_is_paid() {
        let mut one = record();
        let now = at("2027-01-31T10:05");
        assert!(one.is_free(now));
        one.hear(&told(Stands::Agreed, None, Vec::new()), now);
        // That it is to begin is written down by whoever then has it begin.
        assert_eq!((one.standing, one.owes()), (Standing::Pending, Tend::Look));
        one.standing = Standing::Agreed;
        assert_eq!(one.owes(), Tend::Begin);
        assert!(one.may_charge() && !one.is_free(now));
        one.hear(&told(Stands::Active, None, Vec::new()), now);
        assert!(!one.is_subscribed(now));
        assert_eq!(one.renewal(now), Renewal::Never);
    }

    #[test]
    fn it_lasts_as_long_as_it_is_paid() {
        let mut one = paid();
        let until = at("2027-02-28T10:00");
        assert_eq!(one.paid_until_ms(), Some(until));
        assert_eq!(one.renewal(until - 1), Renewal::WillRenew);
        // The provider was not reached since: for as long as that takes.
        assert!(one.is_due(until) && one.is_subscribed(until + 30 * DAY_MS));
        // It was, and is still taking the payment.
        one.hear(&told(Stands::Active, Some(until), Vec::new()), until + 1);
        assert_eq!(one.renewal(until + 1), Renewal::Pending);
        assert!(one.is_subscribed(until + GRACE_MS - 1));
        assert!(!one.is_subscribed(until + GRACE_MS));
        let second = taken("T-2", until + HOUR_MS, Went::Paid);
        let next = Some(at("2027-03-31T10:00"));
        one.hear(
            &told(Stands::Active, next, vec![second]),
            until + 2 * HOUR_MS,
        );
        assert_eq!(one.paid_until_ms(), next);
        assert_eq!(one.payments.len(), 2);
    }

    #[test]
    fn one_that_is_cancelled_lasts_to_the_end_of_what_is_paid() {
        let until = at("2027-02-28T10:00");
        let mut asked = paid();
        asked.to_cancel = true;
        assert_eq!(asked.owes(), Tend::Cancel);
        let mut done = paid();
        done.hear(&told(Stands::Cancelled, None, Vec::new()), until - DAY_MS);
        for one in [asked, done] {
            assert_eq!(one.renewal(until - 1), Renewal::WillNotRenew);
            assert!(!one.is_free(until - 1));
            assert_eq!(one.renewal(until), Renewal::Expired(Expiry::Cancelled));
        }
    }

    #[test]
    fn a_renewal_that_failed_ends_it_until_it_is_paid() {
        let until = at("2027-02-28T10:00");
        let mut one = paid();
        let mut said = told(Stands::Active, Some(until + 5 * DAY_MS), Vec::new());
        said.failed = true;
        one.hear(&said, until + HOUR_MS);
        let now = until + HOUR_MS;
        assert_eq!(one.renewal(now), Renewal::Expired(Expiry::Lapsed));
        // It may still be charged for, so no second one is begun.
        assert!(!one.is_free(now) && !one.is_refused());
        let late = taken("T-2", until + 5 * DAY_MS, Went::Paid);
        let next = Some(at("2027-03-31T10:00"));
        let now = until + 5 * DAY_MS + 1;
        one.hear(&told(Stands::Active, next, vec![late]), now);
        assert_eq!(one.renewal(now), Renewal::WillRenew);
        assert_eq!(one.paid_until_ms(), next);
    }

    #[test]
    fn what_is_given_back_is_had_no_longer() {
        let mut one = paid();
        one.sales_written();
        let now = at("2027-02-05T10:00");
        let back = taken("T-1", at("2027-01-31T10:05"), Went::Refunded);
        one.hear(&told(Stands::Active, one.next_ms, vec![back.clone()]), now);
        assert_eq!(one.renewal(now), Renewal::Expired(Expiry::Refunded));
        let id = SubscriptionId {
            game: GameId(9),
            user: 42,
            item: 7,
        };
        let lines = one.sales(&id);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].id.to_string(), "9/42/T1");
        assert_eq!(lines[0].outcome, Outcome::Declined(REFUNDED.to_owned()));
        // An answer from before does not bring it back.
        let old = taken("T-1", back.at_ms, Went::Paid);
        one.hear(&told(Stands::Active, one.next_ms, vec![old]), now);
        assert!(!one.is_subscribed(now));
    }

    /// One bought in the store of a phone, which says itself how long it lasts.
    fn in_store() -> Subscription {
        let mut one = record();
        one.amount = None;
        one.hand_in("a.token".to_owned());
        assert_eq!((one.standing, one.owes()), (Standing::Agreed, Tend::Begin));
        let first = taken("GPA.1", at("2027-01-31T10:05"), Went::Paid);
        one.hear(
            &lasts(Stands::Active, "2027-02-28T10:05", vec![first]),
            at("2027-01-31T10:06"),
        );
        one
    }

    fn lasts(stands: Stands, until: &str, payments: Vec<Taken>) -> Told {
        let until_ms = Some(at(until));
        Told {
            until_ms,
            ..told(stands, until_ms, payments)
        }
    }

    #[test]
    fn a_store_that_says_how_long_it_lasts_is_gone_by() {
        let mut one = in_store();
        assert!(one.is_in_store());
        assert_eq!(one.price(), Money::new(499, "USD"));
        assert_eq!(one.called(), "I-1");
        // A payment that failed is tried again while it is still had.
        let now = at("2027-02-28T10:30");
        let mut grace = lasts(Stands::Active, "2027-03-07T10:05", Vec::new());
        (grace.failed, grace.next_ms) = (true, None);
        one.hear(&grace, now);
        assert!(one.is_subscribed(now) && !one.is_due(now));
        assert_eq!(one.renewal(now), Renewal::Pending);
        assert!(!one.is_subscribed(at("2027-03-07T10:05")));
        // And then while it is not.
        let now = at("2027-03-08T10:00");
        let mut hold = lasts(Stands::Suspended, "2027-03-07T10:05", Vec::new());
        hold.failed = true;
        one.hear(&hold, now);
        one.sales_written();
        assert!(!one.is_subscribed(now) && !one.is_free(now));
        assert_eq!(one.ask_ms(now), Some(now + DAY_MS));
        // Paid at last, it lasts from then, whatever month the payment is for.
        let now = at("2027-03-20T10:00");
        let second = taken("GPA.1..0", now, Went::Paid);
        one.hear(
            &lasts(Stands::Active, "2027-04-20T10:00", vec![second]),
            now,
        );
        assert_eq!(one.renewal(now), Renewal::WillRenew);
        assert_eq!(one.paid_until_ms(), Some(at("2027-04-20T10:00")));
    }

    #[test]
    fn one_cancelled_in_a_store_is_looked_at_once_more_as_it_ends() {
        let mut one = in_store();
        let until = at("2027-02-28T10:05");
        one.hear(
            &lasts(Stands::Cancelled, "2027-02-28T10:05", Vec::new()),
            until - HOUR_MS,
        );
        assert_eq!(one.renewal(until - 1), Renewal::WillNotRenew);
        one.sales_written();
        assert_eq!(one.ask_ms(until - HOUR_MS), Some(until + 15 * MINUTE_MS));
        // Its player may have taken that back in the last hour.
        assert!(!one.is_due(until - 1) && one.is_due(until));
        one.hear(
            &lasts(Stands::Over, "2027-02-28T10:05", Vec::new()),
            until + HOUR_MS,
        );
        assert!(!one.is_due(until + HOUR_MS) && one.is_free(until + HOUR_MS));
        assert_eq!(one.ask_ms(until + HOUR_MS), None);
    }

    #[test]
    fn what_is_left_of_one_that_ended_early_does_not_pay_for_the_next() {
        let mut one = in_store();
        let now = at("2027-02-10T10:00");
        one.hear(&lasts(Stands::Over, "2027-02-10T10:00", Vec::new()), now);
        assert!(one.is_free(now));
        let mut next = record();
        next.payments = one.payments_before(now);
        assert_eq!(next.payments.len(), 1);
        assert!(next.is_free(now));
    }

    #[test]
    fn the_provider_is_asked_when_there_is_something_to_hear() {
        let until = at("2027-02-28T10:00");
        let mut one = paid();
        let now = at("2027-01-31T10:06");
        assert_eq!(one.ask_ms(now), Some(now + MINUTE_MS), "to be written down");
        one.sales_written();
        assert_eq!(one.ask_ms(now), Some(now + DAY_MS));
        assert_eq!(one.ask_ms(until - HOUR_MS), Some(until + 15 * MINUTE_MS));
        assert_eq!(one.ask_ms(until + 1), Some(until + 1 + 15 * MINUTE_MS));
        one.hear(&told(Stands::Cancelled, None, Vec::new()), until - DAY_MS);
        assert!(one.ask_ms(until - DAY_MS).is_some());
        assert_eq!(one.ask_ms(until), None);
        assert_eq!(record().ask_ms(now), Some(record().made_ms + UNPAID_MS));
    }

    /// The same through a relay, which said so at the same time.
    fn relayed() -> Subscription {
        let mut record = paid();
        record.through = RELAY.to_owned();
        record.token = Some("receipt".to_owned());
        record.seen_ms = record.heard_ms;
        record
    }

    #[test]
    fn through_a_relay_nothing_lasts_longer_than_it_is_paid() {
        let (hosted, mut alone) = (paid(), relayed());
        let end = at("2027-02-28T10:00");
        assert!(alone.is_subscribed(end - 1) && !alone.is_subscribed(end));
        assert!(hosted.is_subscribed(end), "a server waits for what is late");
        assert!(alone.is_unheard(end) && alone.is_due(end));
        assert_eq!(alone.renewal(end), Renewal::Expired(Expiry::Lapsed));
        // The relay says after the end that it goes on and the payment is not there yet.
        alone.heard_ms = end + HOUR_MS / 2;
        alone.seen_ms = alone.heard_ms;
        assert!(alone.is_subscribed(alone.heard_ms));
        assert_eq!(alone.renewal(alone.heard_ms), Renewal::Pending);
        assert!(
            !alone.is_subscribed(alone.heard_ms + FRESH_MS),
            "an old word is none"
        );
        alone.heard_ms = end + GRACE_MS;
        alone.seen_ms = alone.heard_ms;
        assert!(!alone.is_subscribed(alone.heard_ms), "late for too long");
    }

    #[test]
    fn a_month_that_was_seen_to_end_stays_over_when_the_clock_is_set_back() {
        let mut alone = relayed();
        let (end, before) = (at("2027-02-28T10:00"), at("2027-02-10T10:00"));
        assert!(!alone.note_end(before));
        assert!(alone.is_subscribed(before));
        assert!(alone.note_end(end + 5) && !alone.note_end(end + 6));
        assert!(!alone.is_subscribed(before));
        let read = Subscription::read(&alone.write()).unwrap();
        assert!(!read.is_subscribed(before), "it is kept");
        assert!(!paid().note_end(end + 5), "a server has a clock of its own");
    }

    #[test]
    fn what_no_receipt_bears_out_is_asked_for_anew() {
        let mut alone = relayed();
        let now = at("2027-02-01T10:00");
        alone.believe(Some(at("2027-02-28T10:00")));
        assert_eq!(alone, relayed());
        alone.believe(Some(at("2027-02-15T10:00")));
        assert_eq!(alone.paid_until_ms(), Some(at("2027-02-15T10:00")));
        alone.believe(None);
        assert!(!alone.is_subscribed(now));
        assert_eq!(alone.heard_ms, 0);
        assert!(alone.may_charge(), "it can still be cancelled");
    }
}
