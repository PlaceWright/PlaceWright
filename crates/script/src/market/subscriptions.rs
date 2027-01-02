//! The server's side of subscriptions: what each player here has, and having it begun,
//! renewed and cancelled by the provider.
//!
//! Each subscription of each player has one record in the data store, and one thing is done to
//! it at a time here. Other servers and the host may do things to it meanwhile, so each write
//! is over the version that was read, and what it was for is done anew where that has changed.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::rc::Rc;

use mlua::{Lua, Thread, Value as LuaValue};
use placewright_core::{InstanceId, Value};
use placewright_roles::{
    day_in_words, is_guest_name, subscription_number, subscription_text, Begun, Bill, DataError,
    DataReply, Expiry, Goods, ListSubscriptions, Offer, OrderId, Platform, Renewal, Sale, Standing,
    Stands, Subscription, SubscriptionId, Tend, Tended, UserId, Version, Went, UNPAID_MS,
};

use super::server::{
    end_prompt, failure, now, refuse, show_words, user_of, warn, Shows, AGAIN, COMING, NOT_PAID,
    NOT_SOLD, NO_SALES, PATIENCE, SORRY, UNWAITED, WAITED,
};
use super::{player_arg, say, word, words, Kind};
use crate::assets::details::{premium, sold, subscription_arg, when_known, Sold};
use crate::remote::session::is_here;
use crate::remote::{decides, needs};
use crate::runtime::call::{fail, Args};
use crate::runtime::services::settle;
use crate::runtime::signal::fire;
use crate::runtime::Shared;
use crate::stores::{ask_data, has_data};
use crate::values::date_time::of_ms;

pub(super) const STATUS: &str = "GetUserSubscriptionStatusAsync";
pub(super) const DETAILS: &str = "GetUserSubscriptionDetailsAsync";
pub(super) const HISTORY: &str = "GetUserSubscriptionPaymentHistoryAsync";

const SECOND_MS: u64 = 1000;
const MINUTE_MS: u64 = 60 * SECOND_MS;
const DAY_MS: u64 = 24 * 60 * MINUTE_MS;
const YEAR_MS: u64 = 366 * DAY_MS;

/// How old what the provider said may be as a player joins, and as one is prompted.
const JOIN_MS: u64 = 5 * MINUTE_MS;
const PROMPT_MS: u64 = MINUTE_MS;

/// How long a record that was read answers the questions of scripts, and how long a provider
/// is left alone for those after it was asked.
const READ_MS: u64 = 20 * SECOND_MS;
const ASKED_MS: u64 = MINUTE_MS;

/// Seconds between questions about one that renews, and the seconds after the end of a month
/// at which it is asked whether the next is paid.
const EACH_HOUR: f64 = 3600.0;
const AFTER_MONTH: f64 = 90.0;
const AFTER_MONTH_MS: u64 = 90 * SECOND_MS;

/// Seconds a player waits for a first payment the provider has been told to take.
const PAYING: f64 = 60.0;

/// The most of one player that are kept in mind: more than a game may have on Roblox.
const MOST_HELD: usize = 200;

/// How often what was changed meanwhile is done anew.
const MOST_TRIES: u32 = 5;

const MEMBER: u32 = 4;
const NOT_HERE: &str = "the player has left";

const GUEST: &str = "Log in with an account to subscribe. You are playing as a guest, which is \
                     only a key on this device: if it were lost, you would still be charged.";
const CHANGED: &str = "Something changed meanwhile. You have not been charged. Try again.";
const NONE: &str = "You do not have this subscription.";
const TOO_LATE: &str = "You have not agreed yet. If you still do, it begins then.";
const NO_PAYMENTS: &str =
    "This game takes no payments now, so nothing can be cancelled here. Cancel it where you pay \
     for it.";
const CLOSED: &str = "Subscriptions cannot be bought in this game now. You have not been charged.";
const WRONG_CLOCK: &str = "The date on this device is wrong, so this game cannot tell whether you \
                           have this now. Set the date, and start the game again.";
const ELSEWHERE: &str = "You asked for this somewhere else meanwhile. Go on there.";

type Found = Result<Option<Subscription>, String>;
type Then = Box<dyn FnOnce(&Rc<Shared>, &Lua, Found)>;

/// What is to be done with a player's subscription.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Job {
    /// To read its record, and ask the provider where it has something to do or say, or has
    /// not been asked for so long.
    Look { stale_ms: u64 },
    /// To answer a script: the provider is asked only where the record does not say.
    Know,
    /// To have it not renewed.
    Cancel,
    /// To take in what the store of the player's device gave for the record that has this last
    /// part of its order's id.
    Take { unique: String, token: String },
}

/// What is being done.
struct Doing {
    job: Job,
    then: Then,
    tries: u32,
    asked: Option<Tend>,
}

/// A subscription of a player who is here.
struct Held {
    player: InstanceId,
    record: Option<Subscription>,
    version: Option<Version>,
    /// When the record was last read or written, and when the provider was last asked.
    read_ms: u64,
    asked_ms: u64,
    jobs: VecDeque<(Job, Then)>,
    doing: Option<Doing>,
    /// Whether it was had, and was to be renewed, when scripts were last told.
    was: Option<(bool, bool)>,
    /// Since when its player is waited for, and when it is looked at again.
    since: f64,
    look_at: f64,
}

/// One the provider was asked to begin.
struct Beginning {
    id: SubscriptionId,
    player: InstanceId,
    number: u64,
    record: Subscription,
    version: Version,
}

#[derive(Default)]
pub(super) struct SubscriptionState {
    held: RefCell<HashMap<SubscriptionId, Held>>,
    /// When each player's are to be asked for: never again, once they are.
    listed: RefCell<HashMap<InstanceId, f64>>,
    beginning: RefCell<HashMap<OrderId, Beginning>>,
    checked: Cell<u64>,
}

/// What a prompt for a subscription holds of it.
pub(super) struct Wanted {
    id: SubscriptionId,
    version: Option<Version>,
    /// What was paid when the player had it before.
    before: Option<Subscription>,
    /// Of the record this prompt began.
    unique: Option<String>,
    since: f64,
}

impl Wanted {
    pub(super) fn item(&self) -> i64 {
        self.id.item
    }
}

fn state(shared: &Shared) -> &SubscriptionState {
    &shared.market.subscriptions
}

fn id_of(shared: &Shared, player: InstanceId, item: i64) -> SubscriptionId {
    SubscriptionId {
        game: shared.stores.game(),
        user: user_of(shared, player),
        item,
    }
}

fn with<T>(shared: &Shared, id: &SubscriptionId, does: impl FnOnce(&mut Held) -> T) -> Option<T> {
    state(shared).held.borrow_mut().get_mut(id).map(does)
}

/// How players call the provider.
fn title(shared: &Shared, through: &str) -> String {
    let checkout = shared.market.server.checkout.borrow();
    let title = checkout.as_ref().map(|checkout| checkout.title(through));
    title.unwrap_or_else(|| through.to_owned())
}

/// How a player cancels one themself where they pay for it, in a game played alone. Nobody
/// does it for them there once their save is lost.
pub(super) fn by_hand(shared: &Shared, through: &str) -> Option<String> {
    let checkout = shared.market.server.checkout.borrow();
    checkout.as_ref()?.cancelled_by_hand(through)
}

/// A record as it was read, without what of it is not to be believed.
pub(super) fn believed(shared: &Shared, id: &SubscriptionId, record: Subscription) -> Subscription {
    match shared.market.server.checkout.borrow().as_ref() {
        Some(checkout) => checkout.believed(id, record),
        None => record,
    }
}

/// What a player is told of one that is to be cancelled and that the provider does not know of
/// yet, in a game played alone: nothing goes on with it while they do not play.
fn not_passed_on(shared: &Shared, record: &Subscription) -> Option<String> {
    let by_hand = by_hand(shared, &record.through)?;
    let who = title(shared, &record.through);
    Some(format!(
        "This game could not tell {who} yet to cancel it, and tries again whenever you play. Until \
         then you can still be charged: to be sure, cancel it {by_hand}."
    ))
}

// ----- One thing at a time -----

/// Has something done with a player's subscription, after what is being done with it.
fn ask(
    shared: &Rc<Shared>,
    lua: &Lua,
    player: InstanceId,
    id: &SubscriptionId,
    job: Job,
    then: impl FnOnce(&Rc<Shared>, &Lua, Found) + 'static,
) {
    let fresh = || Held {
        player,
        record: None,
        version: None,
        read_ms: 0,
        asked_ms: 0,
        jobs: VecDeque::new(),
        doing: None,
        was: None,
        since: now(shared),
        look_at: f64::INFINITY,
    };
    {
        let mut held = state(shared).held.borrow_mut();
        let held = held.entry(id.clone()).or_insert_with(fresh);
        held.player = player;
        held.jobs.push_back((job, Box::new(then)));
    }
    run(shared, lua, id);
}

fn run(shared: &Rc<Shared>, lua: &Lua, id: &SubscriptionId) {
    let now_ms = shared.stores.unix_ms();
    let begins = with(shared, id, |held| {
        if held.doing.is_some() {
            return None;
        }
        let (job, then) = held.jobs.pop_front()?;
        let is_read = held.read_ms > 0 && now_ms < held.read_ms + READ_MS;
        let is_known = job == Job::Know && is_read;
        held.doing = Some(Doing {
            job,
            then,
            tries: 0,
            asked: None,
        });
        Some(is_known)
    });
    match begins.flatten() {
        Some(true) => go_on(shared, lua, id),
        Some(false) => read(shared, lua, id),
        None => {}
    }
}

fn read(shared: &Rc<Shared>, lua: &Lua, id: &SubscriptionId) {
    let id = id.clone();
    ask_data(
        shared,
        lua,
        id.get(),
        move |shared, lua, reply| match reply {
            Ok(DataReply::Got(entry)) => {
                let now_ms = shared.stores.unix_ms();
                let (record, version) = SubscriptionId::found(entry.as_ref());
                let record = record.map(|record| believed(shared, &id, record));
                with(shared, &id, |held| {
                    held.record = record;
                    held.version = version;
                    held.read_ms = now_ms;
                });
                go_on(shared, lua, &id);
            }
            other => finish(shared, lua, &id, Err(failure(other))),
        },
    );
}

/// The record is as it was last read: does what is to be done next.
fn go_on(shared: &Rc<Shared>, lua: &Lua, id: &SubscriptionId) {
    let now_ms = shared.stores.unix_ms();
    let found = with(shared, id, |held| {
        let job = held.doing.as_ref().map(|doing| doing.job.clone());
        (job, held.record.clone(), held.asked_ms)
    });
    let Some((Some(job), record, asked_ms)) = found else {
        return;
    };
    let Some(mut record) = record else {
        return finish(shared, lua, id, Ok(()));
    };
    let is_waiting = matches!(record.standing, Standing::Made | Standing::Pending);
    let what = match job {
        Job::Cancel if record.may_charge() => {
            // Written first: whoever reads it next goes on with it, if this server stops.
            record.to_cancel = true;
            return write(shared, lua, id, record, Some(Tend::Cancel));
        }
        Job::Cancel if is_waiting => {
            record.lose(now_ms);
            return write(shared, lua, id, record, None);
        }
        Job::Cancel => None,
        Job::Take { unique, token } => {
            let is_known = record.token.as_ref() == Some(&token);
            if is_known && (record.may_charge() || record.was_paid) {
                // Handed in again, as by the next start of the app.
                let rests = now_ms < asked_ms + ASKED_MS || !record.may_charge();
                (!rests).then(|| record.owes())
            } else if takes(&record, &unique, now_ms) {
                // Written first: the thread that looks after the renewals goes on with it, if
                // this server stops.
                record.hand_in(token);
                return write(shared, lua, id, record, Some(Tend::Begin));
            } else {
                let what = format!("user {} handed in a subscription to {}", id.user, id.item);
                let why = match record.is_free(now_ms) {
                    true => "it is not one they began here",
                    false => "they have it already",
                };
                let why = format!(
                    "{why}. It is not acknowledged, so the store of their device gives the money \
                     back"
                );
                warn(shared, &what, why);
                None
            }
        }
        Job::Look { stale_ms } => match record.standing {
            Standing::Pending => record.begun.is_some().then_some(Tend::Look),
            _ if record.owes() != Tend::Look => Some(record.owes()),
            _ if record.is_due(now_ms) => Some(Tend::Look),
            _ if !record.may_charge() && !record.is_subscribed(now_ms) => None,
            _ => {
                let is_stale = now_ms >= record.heard_ms.saturating_add(stale_ms)
                    // The clock was set back since.
                    || now_ms + DAY_MS < record.heard_ms;
                is_stale.then_some(Tend::Look)
            }
        },
        Job::Know => {
            let rests = now_ms < asked_ms + ASKED_MS;
            let unsure = record.is_due(now_ms) || record.owes() != Tend::Look;
            (unsure && !rests).then(|| record.owes())
        }
    };
    match what {
        Some(what) => tend(shared, lua, id, &record, what),
        None => finish(shared, lua, id, Ok(())),
    }
}

fn tend(shared: &Rc<Shared>, lua: &Lua, id: &SubscriptionId, record: &Subscription, what: Tend) {
    let now_ms = shared.stores.unix_ms();
    with(shared, id, |held| {
        held.asked_ms = now_ms;
        if let Some(doing) = &mut held.doing {
            doing.asked = Some(what);
        }
    });
    let mut checkout = shared.market.server.checkout.borrow_mut();
    match checkout.as_mut() {
        Some(checkout) => checkout.tend(id, record, what, now_ms),
        None => {
            drop(checkout);
            finish(shared, lua, id, Ok(()));
        }
    }
}

/// The provider has answered.
pub(super) fn tended(
    shared: &Rc<Shared>,
    lua: &Lua,
    id: &SubscriptionId,
    unique: &str,
    said: &Tended,
) {
    let asked = with(shared, id, |held| {
        let record = held.record.clone().filter(|one| one.unique == unique)?;
        let asked = held.doing.as_mut()?.asked.take()?;
        Some((record, asked))
    });
    // Of a player who has left, or come back since: it is asked again.
    let Some(Some((mut record, asked))) = asked else {
        return;
    };
    let now_ms = shared.stores.unix_ms();
    let was = record.clone();
    if let Some(why) = record.take(said, now_ms) {
        let name = was.called();
        let what = match (record == was, asked) {
            (true, Tend::Cancel) => "is not cancelled yet, and is tried again",
            (true, _) => "cannot be asked after",
            (false, _) => "is over",
        };
        warn(
            shared,
            &format!("the subscription {name} of user {} {what}", id.user),
            why,
        );
        if record == was {
            if record.note_end(now_ms) {
                return write(shared, lua, id, record, None);
            }
            return finish(shared, lua, id, Ok(()));
        }
        if was.token.is_some() && !was.was_paid {
            refused_one(shared, id);
        }
    }
    if let Tended::Told(told) = said {
        if told.is_test && !was.was_paid && record.was_paid {
            let what = format!("the subscription {} of user {}", record.called(), id.user);
            warn(shared, &what, "it is a test: nobody pays real money for it");
        }
    }
    let agreed = matches!(said, Tended::Told(told) if told.stands == Stands::Agreed);
    let next = if agreed && record.standing == Standing::Pending && !record.to_cancel {
        // Written before the provider may take money, so that it is always known of.
        record.standing = Standing::Agreed;
        let now = now(shared);
        with(shared, id, |held| held.since = now);
        Some(Tend::Begin)
    } else {
        Some(Tend::Cancel).filter(|cancel| record.owes() == *cancel && asked != *cancel)
    };
    let mut same = was;
    same.heard_ms = record.heard_ms;
    if same == record && record.standing == Standing::Pending {
        // Nothing worth a write: its player still reads the page.
        return finish(shared, lua, id, Ok(()));
    }
    write(shared, lua, id, record, next);
}

/// Writes what is not in the history of sales yet, then the record, and goes on with what
/// the provider is to be asked next.
fn write(
    shared: &Rc<Shared>,
    lua: &Lua,
    id: &SubscriptionId,
    mut record: Subscription,
    next: Option<Tend>,
) {
    let mut lines = record.sales(id);
    if let Some(line) = lines.pop() {
        return write_lines(shared, lua, id.clone(), (record, next), lines, line, None);
    }
    record.sales_written();
    store(shared, lua, id, record, next);
}

/// Whether what the store of a device gave is for a record. One of another order is too, while
/// the player waits for one and nothing was given: they paid, and began again before the app
/// said so. The provider says whether it is theirs at all.
fn takes(record: &Subscription, unique: &str, now_ms: u64) -> bool {
    let waits = record.standing == Standing::Pending && record.token.is_none();
    record.is_in_store() && record.is_free(now_ms) && (record.unique == unique || waits)
}

/// Counts what a player's device handed in and is no purchase of theirs.
fn refused_one(shared: &Shared, id: &SubscriptionId) {
    let Some(player) = with(shared, id, |held| held.player) else {
        return;
    };
    let mut refused = shared.market.server.refused.borrow_mut();
    *refused.entry(player).or_default() += 1;
}

/// The order a device's store is given for a subscription: what it is to, and the record.
fn order_of(item: i64, unique: &str) -> String {
    format!("{}.{unique}", subscription_text(item))
}

/// Takes in what the store of a player's device gave, if it was for a subscription. The
/// provider alone is believed about it.
pub(super) fn hand_in(
    shared: &Rc<Shared>,
    lua: &Lua,
    player: InstanceId,
    order: &str,
    token: &str,
) -> bool {
    let parts = order.split_once('.');
    let Some((item, unique)) =
        parts.and_then(|(item, unique)| Some((subscription_number(item)?, unique)))
    else {
        return false;
    };
    let id = id_of(shared, player, item);
    if !has_data(shared) || is_one_more(shared, player, &id) {
        return true;
    }
    let job = Job::Take {
        unique: unique.to_owned(),
        token: token.to_owned(),
    };
    ask(shared, lua, player, &id, job, |shared, _, went| {
        // The device tells of it again the next time.
        if let Err(why) = went {
            warn(shared, "what a player bought could not be written", why);
        }
    });
    true
}

/// Whether a player has as many subscriptions in mind here as they may, and not this one.
fn is_one_more(shared: &Shared, player: InstanceId, id: &SubscriptionId) -> bool {
    let held = state(shared).held.borrow();
    let own = held.values().filter(|one| one.player == player).count();
    own >= MOST_HELD && !held.contains_key(id)
}

fn write_lines(
    shared: &Rc<Shared>,
    lua: &Lua,
    id: SubscriptionId,
    (mut record, next): (Subscription, Option<Tend>),
    mut more: Vec<Sale>,
    line: Sale,
    expected: Option<Version>,
) {
    let request = line.request(expected);
    ask_data(shared, lua, request, move |shared, lua, reply| {
        match reply {
            Err(DataError::Conflict(Some(there))) if line.over(&there) => {
                let over = Some(there.version);
                return write_lines(shared, lua, id, (record, next), more, line, over);
            }
            Ok(_) | Err(DataError::Conflict(_)) => match more.pop() {
                Some(line) => {
                    return write_lines(shared, lua, id, (record, next), more, line, None);
                }
                None => record.sales_written(),
            },
            // The record says which are still to be written.
            Err(error) => warn(shared, "a payment could not be written down yet", error),
        }
        store(shared, lua, &id, record, next);
    });
}

fn store(
    shared: &Rc<Shared>,
    lua: &Lua,
    id: &SubscriptionId,
    record: Subscription,
    next: Option<Tend>,
) {
    let Some(version) = with(shared, id, |held| held.version) else {
        return;
    };
    let id = id.clone();
    let request = record.request(&id, version, shared.stores.unix_ms());
    ask_data(
        shared,
        lua,
        request,
        move |shared, lua, reply| match reply {
            Ok(DataReply::Stored(version, _)) => {
                let now_ms = shared.stores.unix_ms();
                with(shared, &id, |held| {
                    held.record = Some(record.clone());
                    held.version = Some(version);
                    held.read_ms = now_ms;
                });
                match next {
                    Some(what) => tend(shared, lua, &id, &record, what),
                    None => finish(shared, lua, &id, Ok(())),
                }
            }
            // Another server changed it: what was to be done is done to what there is now.
            Err(DataError::Conflict(_)) => {
                let tries = with(shared, &id, |held| {
                    let doing = held.doing.as_mut()?;
                    doing.tries += 1;
                    Some(doing.tries)
                });
                match tries.flatten() {
                    Some(tries) if tries < MOST_TRIES => read(shared, lua, &id),
                    _ => finish(
                        shared,
                        lua,
                        &id,
                        Err("it is being changed elsewhere".to_owned()),
                    ),
                }
            }
            other => finish(shared, lua, &id, Err(failure(other))),
        },
    );
}

/// What was being done is done, or could not be.
fn finish(shared: &Rc<Shared>, lua: &Lua, id: &SubscriptionId, went: Result<(), String>) {
    let now_ms = shared.stores.unix_ms();
    let now = now(shared);
    let done = with(shared, id, |held| {
        held.look_at = match &went {
            Ok(()) => now + held.looks_in(now, now_ms),
            Err(_) => now + AGAIN,
        };
        let doing = held.doing.take()?;
        Some((doing.then, held.record.clone()))
    });
    let Some(Some((then, record))) = done else {
        return;
    };
    let tells = changed(shared, lua, id, now_ms);
    then(shared, lua, went.map(|()| record));
    end_if_over(shared, id);
    tell(shared, id, tells);
    run(shared, lua, id);
}

impl Held {
    /// Seconds until it is to be looked at again.
    fn looks_in(&self, now: f64, now_ms: u64) -> f64 {
        let Some(record) = &self.record else {
            return f64::INFINITY;
        };
        let until = record.paid_until_ms().unwrap_or(0);
        let [least, most] = match self.since {
            since if now - since < PATIENCE => WAITED,
            _ => UNWAITED,
        };
        let waited = ((now - self.since) / 20.0).clamp(least, most);
        match record.standing {
            Standing::Pending if now_ms < record.made_ms + UNPAID_MS => waited,
            Standing::Made | Standing::Pending => f64::INFINITY,
            _ if record.owes() != Tend::Look || !record.was_paid && record.may_charge() => waited,
            // Its player has nothing until the relay is reached.
            _ if record.is_by_relay() && record.is_due(now_ms) => WAITED[1],
            Standing::Active if now_ms < until => {
                let left = (until - now_ms) as f64 / 1000.0;
                EACH_HOUR.min(left + AFTER_MONTH)
            }
            Standing::Active => UNWAITED[1],
            Standing::Suspended => EACH_HOUR,
            _ if record.is_subscribed(now_ms) => EACH_HOUR,
            _ => f64::INFINITY,
        }
    }
}

// ----- What scripts are told -----

/// What is to be told of a subscription that has changed.
#[derive(Default)]
struct Tells {
    status: Option<InstanceId>,
    membership: Option<InstanceId>,
}

/// Takes in how a subscription stands for scripts now, and gives who it has changed for.
fn changed(shared: &Shared, lua: &Lua, id: &SubscriptionId, now_ms: u64) -> Tells {
    let found = with(shared, id, |held| {
        let record = held.record.as_ref();
        let is = record.map_or((false, false), |record| {
            (record.is_subscribed(now_ms), record.is_renewing(now_ms))
        });
        let was = held.was.replace(is);
        (held.player, is, was)
    });
    let Some((player, is, was)) = found else {
        return Tells::default();
    };
    if was == Some(is) || !is_here(shared, player) {
        return Tells::default();
    }
    let mut tells = Tells {
        // How it stood when the player came is no change.
        status: was.map(|_| player),
        membership: None,
    };
    if premium(shared, lua) == Some(id.item) {
        let mut model = shared.model.borrow_mut();
        if model.read(player).flag("HasRobloxSubscription", false) != is.0 {
            let kind = Value::enum_item("MembershipType", if is.0 { MEMBER } else { 0 });
            let _ = model.set_unchecked(player, "MembershipType", kind);
            let _ = model.set_unchecked(player, "HasRobloxSubscription", Value::Bool(is.0));
            tells.membership = Some(player);
        }
    }
    tells
}

fn tell(shared: &Shared, id: &SubscriptionId, tells: Tells) {
    let Ok(players) = shared.model.borrow_mut().create_service("Players") else {
        return;
    };
    if let Some(player) = tells.status {
        let args = [
            Value::Instance(Some(player)),
            Value::string(subscription_text(id.item)),
        ];
        fire(shared, players, "UserSubscriptionStatusChanged", &args);
    }
    if let Some(player) = tells.membership {
        let args = [Value::Instance(Some(player))];
        fire(shared, players, "PlayerMembershipChanged", &args);
    }
}

// ----- Prompts -----

/// Prompts a player to subscribe to something, or to cancel it.
pub(super) fn prompted(
    shared: &Rc<Shared>,
    lua: &Lua,
    player: InstanceId,
    number: u64,
    kind: Kind,
    item: i64,
) {
    let found = sold(shared, lua, Goods::Subscription, item);
    let told = |message: &str| {
        let shows = Shows {
            name: found.as_ref().map_or("", |found| &found.name),
            message,
            ..Shows::default()
        };
        show_words(shared, player, number, shows);
    };
    if item == 0 {
        return told(NOT_SOLD);
    }
    if !has_data(shared) || shared.market.server.checkout.borrow().is_none() {
        return told(match kind {
            Kind::Cancel => NO_PAYMENTS,
            _ => NO_SALES,
        });
    }
    let id = id_of(shared, player, item);
    if is_one_more(shared, player, &id) {
        // A client may ask for any id there could be.
        return told(NOT_SOLD);
    }
    let job = Job::Look {
        stale_ms: PROMPT_MS,
    };
    ask(
        shared,
        lua,
        player,
        &id.clone(),
        job,
        move |shared, _, went| {
            let record = match went {
                Ok(record) => record,
                Err(why) => {
                    warn(shared, "a player's subscription could not be read", why);
                    let shows = Shows {
                        message: SORRY,
                        ..Shows::default()
                    };
                    return show_words(shared, player, number, shows);
                }
            };
            let version = with(shared, &id, |held| held.version).flatten();
            let wanted = Wanted {
                id,
                version,
                before: record.clone(),
                unique: None,
                since: 0.0,
            };
            set_wanted(shared, player, number, wanted);
            match kind {
                Kind::Cancel => show_cancel(shared, player, number, record, found),
                _ => show_offer(shared, player, number, item, record, found),
            }
        },
    );
}

fn set_wanted(shared: &Shared, player: InstanceId, number: u64, wanted: Wanted) {
    let mut prompts = shared.market.server.prompts.borrow_mut();
    if let Some(prompt) = prompts.get_mut(&player).filter(|one| one.number == number) {
        prompt.wanted = Some(wanted);
    }
}

/// How one that the player has stands, in words, and whether there is anything to cancel.
/// `left` is [`not_passed_on`].
fn stands_as(
    record: &Subscription,
    now_ms: u64,
    who: &str,
    left: Option<String>,
) -> (String, bool) {
    let each = record.price().map(|amount| format!(" for {amount}"));
    let each = each.unwrap_or_default();
    let until = record.paid_until_ms().map(day_in_words);
    let until = until.unwrap_or_default();
    let message = match record.renewal(now_ms) {
        _ if record.to_cancel && left.is_some() => {
            let left = left.unwrap_or_default();
            match record.is_subscribed(now_ms) {
                true => format!("You have this until {until}. {left}"),
                false => left,
            }
        }
        _ if record.is_unheard(now_ms) && record.is_clock_ahead() => WRONG_CLOCK.to_owned(),
        _ if record.is_unheard(now_ms) => format!(
            "You had this until {until}. It renews by itself, and this game cannot learn from {who} \
             now whether the next month is paid. You have it again as soon as it can: see that \
             you are online."
        ),
        Renewal::WillRenew => {
            format!("You have this. It renews each month{each}, next on {until}.")
        }
        Renewal::Pending if record.failed => format!(
            "You have this until {until}. The last payment did not go through, and is tried again \
             until then. See how you pay in {who}."
        ),
        Renewal::Pending => {
            format!("You have this. It renews each month{each}; the payment of {until} is due.")
        }
        Renewal::WillNotRenew if record.may_charge() => match record.to_cancel {
            true => format!(
                "You have this until {until}. It is being cancelled, and is not charged for after."
            ),
            false => format!("You have this until {until}. Its payments are stopped for now."),
        },
        Renewal::WillNotRenew => format!(
            "You have this until {until}. It does not renew. You can subscribe again after that."
        ),
        _ if is_paused(record) => format!(
            "It is paused in {who}, so you do not have this now. It goes on, and is paid again, \
             when the pause is over. To end the pause, go to {who}."
        ),
        _ if record.may_charge() && !record.was_paid => {
            "You have asked for this, and the payment is on its way.".to_owned()
        }
        _ => "The last payment did not go through, so you do not have this now. To subscribe \
              again, cancel this one first."
            .to_owned(),
    };
    (message, record.may_charge() && !record.to_cancel)
}

/// Whether the player has it rest for a time, which a store of their device lets them.
pub(super) fn is_paused(record: &Subscription) -> bool {
    record.standing == Standing::Suspended && record.lasts_ms.is_some() && !record.failed
}

/// What a player's client runs on.
fn platform_of(shared: &Shared, player: InstanceId) -> Platform {
    let platforms = shared.market.server.platforms.borrow();
    platforms.get(&player).copied().unwrap_or(Platform::Desktop)
}

/// Where a subscription is paid, in words. An app from a device's store may not lead its
/// player to another way to pay, so one of those is not named there.
pub(super) fn who(shared: &Shared, player: InstanceId, record: &Subscription) -> String {
    let platform = platform_of(shared, player);
    let is_named = platform != Platform::Android || record.is_in_store();
    match is_named {
        true => title(shared, &record.through),
        false => "the place where you pay for it".to_owned(),
    }
}

fn show_offer(
    shared: &Shared,
    player: InstanceId,
    number: u64,
    item: i64,
    record: Option<Subscription>,
    found: Option<Sold>,
) {
    let now_ms = shared.stores.unix_ms();
    let name = found.as_ref().map(|found| found.name.clone());
    if let Some(record) = record.filter(|record| !record.is_free(now_ms)) {
        let left = not_passed_on(shared, &record);
        let (message, can_cancel) = stands_as(&record, now_ms, &who(shared, player, &record), left);
        let shows = Shows {
            name: &name.unwrap_or(record.name),
            message: &message,
            can_cancel,
            ..Shows::default()
        };
        return show_words(shared, player, number, shows);
    }
    let name = name.unwrap_or_default();
    let platform = platform_of(shared, player);
    let (offer, wants_account, is_test) = {
        let checkout = shared.market.server.checkout.borrow();
        let Some(checkout) = checkout.as_ref() else {
            return;
        };
        (
            checkout.offer_subscription(platform, item),
            checkout.wants_account(),
            checkout.is_test(),
        )
    };
    let is_guest = {
        let called = shared.model.borrow().read(player).text("Name");
        let user = UserId(user_of(shared, player));
        is_guest_name(user, &called.unwrap_or_default())
    };
    let price = found.as_ref().and_then(|found| found.price);
    let (offer, amount) = match (price, offer) {
        (None, _) => return tell_why(shared, player, number, &name, NOT_SOLD),
        (_, Err(why)) => return tell_why(shared, player, number, &name, &why),
        _ if wants_account && is_guest => {
            return tell_why(shared, player, number, &name, GUEST);
        }
        (Some((_, amount)), Ok(offer)) => (offer, amount),
    };
    // The store of the player's device has a price of its own, which the client asks it for.
    let product = offer.product.clone().unwrap_or_default();
    let pays = match product.is_empty() {
        true => amount.to_string(),
        false => "this price".to_owned(),
    };
    let who = title(shared, &offer.through);
    let by_hand = by_hand(shared, &offer.through);
    let mut note = format!(
        "You pay {pays} now, and again each month by itself until you cancel. To cancel, open \
         this again{}.",
        match &by_hand {
            _ if is_test => String::new(),
            None => format!(", or use {who}"),
            Some(by_hand) => format!(", or cancel it {by_hand}"),
        }
    );
    if by_hand.is_some() {
        // Said before they pay, as nobody can help them after.
        let _ = write!(
            note,
            " What you get is kept only in this game's save on this device. If you lose the save, \
             you lose the subscription here, nobody can restore it, and {who} goes on charging \
             you until you cancel it there."
        );
    }
    let price = match product.is_empty() {
        true => format!("{amount} each month"),
        false => String::new(),
    };
    offers(shared, player, number, found, Some(offer));
    let shows = Shows {
        name: &name,
        price: &price,
        product: &product,
        note: &note,
        is_test,
        ..Shows::default()
    };
    show_words(shared, player, number, shows);
}

/// Keeps what a prompt offers.
fn offers(
    shared: &Shared,
    player: InstanceId,
    number: u64,
    found: Option<Sold>,
    offer: Option<Offer>,
) {
    let mut prompts = shared.market.server.prompts.borrow_mut();
    if let Some(prompt) = prompts.get_mut(&player).filter(|one| one.number == number) {
        prompt.sold = found;
        prompt.offer = offer;
        prompt.offered = true;
    }
}

fn tell_why(shared: &Shared, player: InstanceId, number: u64, name: &str, message: &str) {
    let shows = Shows {
        name,
        message,
        ..Shows::default()
    };
    show_words(shared, player, number, shows);
}

fn show_cancel(
    shared: &Shared,
    player: InstanceId,
    number: u64,
    record: Option<Subscription>,
    found: Option<Sold>,
) {
    let now_ms = shared.stores.unix_ms();
    let listed = found.as_ref().map(|found| found.name.clone());
    let record = record.filter(|record| !record.is_free(now_ms));
    let Some(record) = record else {
        let name = listed.unwrap_or_default();
        return tell_why(shared, player, number, &name, NONE);
    };
    let name = listed.unwrap_or_else(|| record.name.clone());
    if !record.may_charge() {
        let (message, _) = stands_as(&record, now_ms, &who(shared, player, &record), None);
        return tell_why(shared, player, number, &name, &message);
    }
    let note = match record.paid_until_ms().filter(|until| now_ms < *until) {
        Some(until) => format!(
            "You keep it until {}, which is paid for, and are not charged again.",
            day_in_words(until)
        ),
        None => "You are not charged for it again.".to_owned(),
    };
    let price = record.price().map(|amount| format!("{amount} each month"));
    offers(shared, player, number, found, None);
    let shows = Shows {
        name: &name,
        price: &price.unwrap_or_default(),
        note: &note,
        is_test: record.is_test(),
        ..Shows::default()
    };
    show_words(shared, player, number, shows);
}

// ----- Beginning and cancelling -----

/// The player wants what it was offered.
pub(super) fn wants(
    shared: &Rc<Shared>,
    lua: &Lua,
    player: InstanceId,
    number: u64,
    back: Option<String>,
) {
    let (kind, id) = {
        let mut prompts = shared.market.server.prompts.borrow_mut();
        let prompt = prompts.get_mut(&player).filter(|one| one.number == number);
        // Once for each prompt, whatever the client says.
        let Some(prompt) = prompt.filter(|one| one.offered) else {
            return;
        };
        let Some(wanted) = &prompt.wanted else {
            return;
        };
        prompt.offered = false;
        prompt.tried = true;
        (prompt.kind, wanted.id.clone())
    };
    match kind {
        Kind::Cancel => cancel(shared, lua, player, number, &id),
        _ => subscribe(shared, lua, player, number, back),
    }
}

fn cancel(shared: &Rc<Shared>, lua: &Lua, player: InstanceId, number: u64, id: &SubscriptionId) {
    ask(
        shared,
        lua,
        player,
        id,
        Job::Cancel,
        move |shared, _, went| {
            let now_ms = shared.stores.unix_ms();
            let record = match went {
                Ok(Some(record)) => record,
                Ok(None) => return end_prompt(shared, player, number, false, NONE),
                Err(why) => {
                    warn(shared, "a subscription could not be cancelled", why);
                    let why = "It could not be cancelled now. Nothing was changed. Try again.";
                    return end_prompt(shared, player, number, false, why);
                }
            };
            let until = record.paid_until_ms().filter(|until| now_ms < *until);
            let keeps = until.map(|until| format!(" You keep it until {}.", day_in_words(until)));
            let keeps = keeps.unwrap_or_default();
            let left = not_passed_on(shared, &record);
            let (done, message) = match record.may_charge() {
                true if left.is_some() => (false, format!("{}{keeps}", left.unwrap_or_default())),
                false => (true, format!("It is cancelled.{keeps}")),
                true => (
                    false,
                    format!(
                        "This could not be passed on to {} yet. It is cancelled as soon as it can be: you need \
                     not ask again.{keeps}",
                        who(shared, player, &record)
                    ),
                ),
            };
            end_prompt(shared, player, number, done, &message);
        },
    );
}

/// Writes the record of a new subscription, then has the provider begin it.
fn subscribe(
    shared: &Rc<Shared>,
    lua: &Lua,
    player: InstanceId,
    number: u64,
    back: Option<String>,
) {
    let made = {
        let mut prompts = shared.market.server.prompts.borrow_mut();
        let mut checkout = shared.market.server.checkout.borrow_mut();
        let prompt = prompts.get_mut(&player);
        let (Some(prompt), Some(checkout)) = (prompt, checkout.as_mut()) else {
            return;
        };
        let sold = prompt.sold.as_ref();
        let sold = sold.and_then(|sold| Some((sold.name.clone(), sold.price?)));
        let (Some((name, (robux, amount))), Some(offer), Some(wanted)) =
            (sold, prompt.offer.clone(), prompt.wanted.as_mut())
        else {
            return;
        };
        let unique = checkout.unique();
        wanted.unique = Some(unique.clone());
        wanted.since = now(shared);
        let place = {
            let model = shared.model.borrow();
            model.read(model.root()).whole("PlaceId", 0)
        };
        let id = wanted.id.clone();
        let record = Subscription {
            unique: unique.clone(),
            name: name.clone(),
            through: offer.through.clone(),
            robux,
            amount: offer.product.is_none().then_some(amount),
            place: u64::try_from(place).unwrap_or(0),
            made_ms: shared.stores.unix_ms(),
            begun: None,
            terms: None,
            token: None,
            standing: Standing::Made,
            to_cancel: false,
            is_orphan: false,
            failed: false,
            was_paid: false,
            next_ms: None,
            lasts_ms: None,
            heard_ms: 0,
            seen_ms: 0,
            payments: wanted
                .before
                .take()
                .map_or_else(Vec::new, |one| one.payments_before(shared.stores.unix_ms())),
        };
        let bill = Bill {
            through: offer.through,
            order: OrderId {
                game: id.game,
                user: id.user,
                unique,
            },
            goods: Goods::Subscription,
            item: id.item,
            name,
            amount,
            back,
        };
        (id, record, wanted.version, bill)
    };
    let (id, record, version, bill) = made;
    // Over the version the player was shown, so that only one of two that ask at once may.
    let request = record.request(&id, version, shared.stores.unix_ms());
    ask_data(shared, lua, request, move |shared, _, reply| {
        let version = match reply {
            Ok(DataReply::Stored(version, _)) => version,
            Err(DataError::Conflict(_)) => return refuse(shared, player, number, CHANGED),
            other => {
                let why = failure(other);
                warn(shared, "a player's subscription could not be written", why);
                return refuse(shared, player, number, SORRY);
            }
        };
        let begins = Beginning {
            id,
            player,
            number,
            record,
            version,
        };
        let mut beginning = state(shared).beginning.borrow_mut();
        beginning.insert(bill.order.clone(), begins);
        drop(beginning);
        if let Some(checkout) = shared.market.server.checkout.borrow_mut().as_mut() {
            checkout.begin(&bill);
        }
    });
}

/// The provider has begun one, or not. Gives what it said back if it is of an order.
pub(super) fn begun(
    shared: &Rc<Shared>,
    lua: &Lua,
    order: &OrderId,
    said: Result<Begun, String>,
) -> Option<Result<Begun, String>> {
    let begins = state(shared).beginning.borrow_mut().remove(order);
    let Some(Beginning {
        id,
        player,
        number,
        mut record,
        version,
    }) = begins
    else {
        return Some(said);
    };
    let page = match said {
        Ok(Begun::Terms {
            address,
            payment,
            terms,
        }) => {
            record.begun = Some(payment);
            record.terms = Some(terms);
            record.standing = Standing::Pending;
            Some(word(words::PAY, [number.to_string(), address], Vec::new()))
        }
        Ok(Begun::Store { product, account }) if record.is_in_store() => {
            record.standing = Standing::Pending;
            let order = order_of(id.item, &record.unique);
            let texts = [number.to_string(), order, product, account];
            Some(word(words::STORE, texts, Vec::new()))
        }
        Ok(Begun::Paid) => {
            record.standing = Standing::Active;
            None
        }
        other => {
            let (says, why) = match other {
                Ok(Begun::Closed(why)) => (CLOSED, why),
                Ok(_) => (SORRY, "it is not the way that was offered".to_owned()),
                Err(why) => (SORRY, why),
            };
            warn(shared, "a player's subscription could not begin", why);
            // What was written is of no harm: nobody was shown where to agree.
            refuse(shared, player, number, says);
            return None;
        }
    };
    // Its name at the provider is written down before the player is shown where to agree.
    let request = record.request(&id, Some(version), shared.stores.unix_ms());
    ask_data(shared, lua, request, move |shared, lua, reply| {
        match reply {
            Ok(DataReply::Stored(..)) => {}
            Err(DataError::Conflict(_)) => return refuse(shared, player, number, ELSEWHERE),
            other => {
                let why = failure(other);
                warn(shared, "a player's subscription could not be written", why);
                return refuse(shared, player, number, SORRY);
            }
        }
        let is_open = {
            let prompts = shared.market.server.prompts.borrow();
            prompts.get(&player).is_some_and(|one| one.number == number)
        };
        let now = now(shared);
        if let Some(page) = page.filter(|_| is_open) {
            say(shared, player, page);
        }
        let look = Job::Look { stale_ms: 0 };
        ask(
            shared,
            lua,
            player,
            &id.clone(),
            look,
            move |shared, _, _| {
                with(shared, &id, |held| {
                    held.since = now;
                    held.look_at = held.look_at.min(now + WAITED[0]);
                });
            },
        );
    });
    None
}

/// Ends the prompt a subscription was begun from, if it is open and there is no more to wait
/// for.
fn end_if_over(shared: &Shared, id: &SubscriptionId) {
    let Some((player, Some(record))) = with(shared, id, |held| (held.player, held.record.clone()))
    else {
        return;
    };
    let begun = {
        let prompts = shared.market.server.prompts.borrow();
        let prompt = prompts.get(&player);
        let wanted = prompt.and_then(|prompt| Some((prompt.number, prompt.wanted.as_ref()?)));
        let wanted = wanted.filter(|(_, wanted)| wanted.id == *id);
        wanted.and_then(|(number, one)| Some((number, one.unique.clone()?, one.since)))
    };
    let Some((number, unique, since)) = begun else {
        return;
    };
    let now_ms = shared.stores.unix_ms();
    let waited = now(shared) - since;
    let end = match record.standing {
        _ if record.is_subscribed(now_ms) => Some((true, "")),
        // Another of the player's devices began one after this.
        // Until this one's own record is written, what was read is the one before.
        _ if record.unique != unique => {
            let is_new = record.made_ms >= now_ms.saturating_sub(UNPAID_MS);
            (is_new && waited > WAITED[1]).then_some((false, ELSEWHERE))
        }
        Standing::Cancelled | Standing::Over | Standing::Suspended => Some((false, NOT_PAID)),
        _ if record.to_cancel => Some((false, NOT_PAID)),
        Standing::Agreed | Standing::Active if waited > PAYING => {
            let is_long = with(shared, id, |held| now(shared) - held.since > PAYING);
            (is_long == Some(true)).then_some((false, COMING))
        }
        Standing::Pending if waited > PATIENCE => Some((false, TOO_LATE)),
        _ => None,
    };
    if let Some((bought, why)) = end {
        end_prompt(shared, player, number, bought, why);
    }
}

// ----- Each step -----

pub(super) fn step(shared: &Rc<Shared>, lua: &Lua, players: &[InstanceId]) {
    let state = state(shared);
    let gone: Vec<_> = {
        let mut held = state.held.borrow_mut();
        let ids = held
            .iter()
            .filter(|(_, one)| !players.contains(&one.player));
        let ids: Vec<_> = ids.map(|(id, _)| id.clone()).collect();
        ids.iter().filter_map(|id| held.remove(id)).collect()
    };
    for one in gone {
        let thens = one.doing.map(|doing| doing.then);
        let thens = thens
            .into_iter()
            .chain(one.jobs.into_iter().map(|(_, then)| then));
        for then in thens {
            then(shared, lua, Err(NOT_HERE.to_owned()));
        }
    }
    state
        .listed
        .borrow_mut()
        .retain(|player, _| players.contains(player));
    let now = now(shared);
    for player in players {
        let at = state.listed.borrow().get(player).copied();
        if at.is_none_or(|at| at <= now) {
            state.listed.borrow_mut().insert(*player, f64::INFINITY);
            let player = *player;
            when_known(shared, lua, move |shared, lua| list(shared, lua, player));
        }
    }
    // What is paid for ends by the clock, and not by anything that is heard.
    let now_ms = shared.stores.unix_ms();
    let ids: Vec<_> = match state.checked.replace(now_ms / SECOND_MS) == now_ms / SECOND_MS {
        true => Vec::new(),
        false => {
            let held = state.held.borrow();
            let known = held.iter().filter(|(_, one)| one.was.is_some());
            known.map(|(id, _)| id.clone()).collect()
        }
    };
    for id in ids {
        let tells = changed(shared, lua, &id, now_ms);
        tell(shared, &id, tells);
        // By the date, however long the machine slept meanwhile.
        with(shared, &id, |held| {
            let record = held.record.as_ref();
            let asked_ms = held.asked_ms;
            let late = |until: u64| now_ms >= until + AFTER_MONTH_MS && asked_ms < until;
            let until = record.and_then(Subscription::paid_until_ms);
            if record.is_some_and(|one| one.is_due(now_ms)) && until.is_some_and(late) {
                held.look_at = held.look_at.min(now);
            }
        });
    }
    let due: Vec<_> = {
        let mut held = state.held.borrow_mut();
        let rests = |one: &Held| one.doing.is_none() && one.jobs.is_empty();
        let due = held
            .iter_mut()
            .filter(|(_, one)| rests(one) && one.look_at <= now);
        due.map(|(id, one)| {
            one.look_at = f64::INFINITY;
            (id.clone(), one.player)
        })
        .collect()
    };
    for (id, player) in due {
        let look = Job::Look { stale_ms: 0 };
        ask(shared, lua, player, &id, look, |shared, _, went| {
            if let Err(why) = went {
                warn(
                    shared,
                    "a player's subscription could not be looked at",
                    why,
                );
            }
        });
    }
}

/// Finds what subscriptions a player who has come has.
fn list(shared: &Rc<Shared>, lua: &Lua, player: InstanceId) {
    let list = ListSubscriptions {
        game: shared.stores.game(),
        user: Some(user_of(shared, player)),
        due_ms: None,
        limit: 100,
    };
    ask_data(shared, lua, list.request(), move |shared, lua, reply| {
        if !is_here(shared, player) {
            return;
        }
        let reply = match reply {
            Ok(reply) => reply,
            Err(why) => {
                warn(shared, "a player's subscriptions could not be read", why);
                let again = now(shared) + AGAIN;
                state(shared).listed.borrow_mut().insert(player, again);
                return;
            }
        };
        for (id, ..) in list.read(reply) {
            let look = Job::Look { stale_ms: JOIN_MS };
            ask(shared, lua, player, &id, look, |shared, _, went| {
                if let Err(why) = went {
                    warn(
                        shared,
                        "a player's subscription could not be looked at",
                        why,
                    );
                }
            });
        }
    });
}

// ----- Methods -----

/// Reads what a player has, for a script that waits.
fn know(
    lua: &Lua,
    shared: &Rc<Shared>,
    args: &Args,
    thread: Thread,
    tell: impl FnOnce(&Shared, &Lua, Option<Subscription>) -> mlua::Result<LuaValue> + 'static,
) -> mlua::Result<()> {
    needs(decides(shared), args.name(), "server")?;
    let player = player_arg(shared, args)?;
    let item = subscription_arg(args, 2)?;
    record_of(shared, lua, player, item, move |shared, lua, went| {
        let told = went
            .or_else(fail)
            .and_then(|record| tell(shared, lua, record));
        settle(shared, lua, thread, told.map(|told| vec![told]));
    });
    Ok(())
}

fn record_of(
    shared: &Rc<Shared>,
    lua: &Lua,
    player: InstanceId,
    item: i64,
    then: impl FnOnce(&Rc<Shared>, &Lua, Found) + 'static,
) {
    // A game with nowhere to keep it has sold nothing.
    if !has_data(shared) {
        return then(shared, lua, Ok(None));
    }
    if !is_here(shared, player) {
        return then(shared, lua, Err(NOT_HERE.to_owned()));
    }
    let id = id_of(shared, player, item);
    ask(shared, lua, player, &id, Job::Know, then);
}

pub(super) fn status(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    know(lua, shared, args, thread, |shared, lua, record| {
        let now_ms = shared.stores.unix_ms();
        let told = lua.create_table()?;
        let is = |of: fn(&Subscription, u64) -> bool| {
            record.as_ref().is_some_and(|record| of(record, now_ms))
        };
        told.raw_set("IsSubscribed", is(Subscription::is_subscribed))?;
        told.raw_set("IsRenewing", is(Subscription::is_renewing))?;
        Ok(LuaValue::Table(told))
    })
}

pub(super) fn details(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    know(lua, shared, args, thread, |shared, lua, record| {
        let now_ms = shared.stores.unix_ms();
        let renewal = record.as_ref().map(|record| record.renewal(now_ms));
        let renewal = renewal.unwrap_or(Renewal::Never);
        let until = record.and_then(|record| record.until_ms());
        let (of, renews, ends, why) = match renewal {
            Renewal::Never => (0, None, None, None),
            Renewal::WillRenew => (1, until, None, None),
            Renewal::WillNotRenew => (2, None, until, None),
            Renewal::Pending => (3, until, None, None),
            Renewal::Expired(why) => (4, None, until, Some(why)),
        };
        let told = lua.create_table()?;
        let of = Value::enum_item("SubscriptionState", of);
        told.raw_set("SubscriptionState", shared.to_lua(lua, &of)?)?;
        for (name, at) in [("NextRenewTime", renews), ("ExpireTime", ends)] {
            if let Some(at) = at {
                told.raw_set(name, shared.to_lua(lua, &of_ms(at))?)?;
            }
        }
        if let Some(why) = why {
            let why = match why {
                Expiry::Cancelled => 2,
                Expiry::Refunded => 3,
                Expiry::Lapsed => 4,
            };
            let inner = lua.create_table()?;
            let why = Value::enum_item("SubscriptionExpirationReason", why);
            inner.raw_set("ExpirationReason", shared.to_lua(lua, &why)?)?;
            told.raw_set("ExpirationDetails", inner)?;
        }
        Ok(LuaValue::Table(told))
    })
}

/// The payments of the last year, the newest first.
pub(super) fn history(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    know(lua, shared, args, thread, |shared, lua, record| {
        let oldest = shared.stores.unix_ms().saturating_sub(YEAR_MS);
        let told = lua.create_table()?;
        let payments = record.map_or_else(Vec::new, |record| record.payments);
        for payment in payments.iter().rev() {
            let status = match payment.went {
                Went::Paid => 0,
                Went::Refunded => 1,
                Went::Failed => continue,
            };
            if payment.from_ms < oldest {
                continue;
            }
            let one = lua.create_table()?;
            one.raw_set(
                "CycleStartTime",
                shared.to_lua(lua, &of_ms(payment.from_ms))?,
            )?;
            one.raw_set(
                "CycleEndTime",
                shared.to_lua(lua, &of_ms(payment.until_ms))?,
            )?;
            let status = Value::enum_item("SubscriptionPaymentStatus", status);
            one.raw_set("PaymentStatus", shared.to_lua(lua, &status)?)?;
            told.raw_push(one)?;
        }
        Ok(LuaValue::Table(told))
    })
}

/// Since when a player has the subscription that stands for Roblox Premium.
pub(super) fn member(
    shared: &Rc<Shared>,
    lua: &Lua,
    player: InstanceId,
    then: impl FnOnce(&Rc<Shared>, &Lua, mlua::Result<Option<u64>>) + 'static,
) {
    when_known(shared, lua, move |shared, lua| {
        let Some(item) = premium(shared, lua) else {
            return then(shared, lua, Ok(None));
        };
        record_of(shared, lua, player, item, move |shared, lua, went| {
            let now_ms = shared.stores.unix_ms();
            let had = |record: &Subscription| record.is_subscribed(now_ms);
            let since = went.map(|record| record.filter(had).map(|record| record.made_ms));
            then(shared, lua, since.or_else(fail));
        });
    });
}
