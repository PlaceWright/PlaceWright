//! What a player sees of the subscriptions they have in a game, in the game's own menu, so
//! that they find and cancel them though the game has no button for it.
//!
//! A client asks for its own player's alone: it names nobody, and the server lists those of
//! the user it knows the client to be. Cancelling one goes the way a script's prompt does.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use mlua::Lua;
use placewright_core::word::Word;
use placewright_core::InstanceId;
use placewright_roles::{
    day_in_words, Goods, ListSubscriptions, Renewal, Subscription, SubscriptionId,
};

use super::server::{now, user_of, warn};
use super::subscriptions::{believed, by_hand, is_paused, who};
use super::{say, word, words, Kind};
use crate::assets::details::{sold, when_known};
use crate::remote::session::{is_here, local_player};
use crate::runtime::{Runtime, Shared};
use crate::stores::{ask_data, has_data};

/// Seconds between two questions of one client that are answered, and between two that a
/// client asks, which waits for the answer of the first no longer than that.
const ANSWERED: f64 = 1.0;
const ASKED: f64 = 2.0;

/// The most that are listed: more than a game may have on Roblox.
const MOST: u32 = 100;

/// A subscription the player has in this game, as the game's own menu lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnSubscription {
    /// The number of its id.
    pub id: i64,
    pub name: String,
    /// As `$4.99 each month`.
    pub price: String,
    /// When it renews or ends, or what is wrong with it, in words.
    pub stands: String,
    pub can_cancel: bool,
}

/// What the client knows of the subscriptions its player has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum OwnSubscriptions {
    /// The server has not said yet.
    #[default]
    Unknown,
    /// The server could not read them.
    Failed,
    Known(Vec<OwnSubscription>),
}

#[derive(Default)]
pub(super) struct ListingState {
    client: RefCell<Asking>,
    /// The server's: when each player is answered again, which is never while an answer is
    /// under way.
    answers: RefCell<HashMap<InstanceId, f64>>,
}

impl ListingState {
    pub(super) fn forget(&self, here: impl Fn(&InstanceId) -> bool) {
        self.answers.borrow_mut().retain(|player, _| here(player));
    }
}

/// The client's side of it.
#[derive(Default)]
struct Asking {
    known: OwnSubscriptions,
    /// Those of an answer that is not all here, and the call it is of.
    coming: Vec<OwnSubscription>,
    coming_of: u64,
    last_call: u64,
    /// The first call whose answer is new enough; none once it is here.
    wanted: Option<u64>,
    /// When it may be asked again.
    at: f64,
    /// Whether it was ever asked.
    begun: bool,
}

// ----- The server -----

/// Tells a player which subscriptions they have.
pub(super) fn answer(shared: &Rc<Shared>, lua: &Lua, player: InstanceId, said: &Word) {
    let Ok(call) = said.details.text(0).parse::<u64>() else {
        return;
    };
    {
        let mut answers = shared.market.listing.answers.borrow_mut();
        let at = answers.entry(player).or_default();
        // One that is dropped is asked again.
        if now(shared) < *at {
            return;
        }
        *at = f64::INFINITY;
    }
    when_known(shared, lua, move |shared, lua| {
        if !has_data(shared) {
            return tell(shared, player, call, Ok(Vec::new()));
        }
        let list = ListSubscriptions {
            game: shared.stores.game(),
            user: Some(user_of(shared, player)),
            due_ms: None,
            limit: MOST,
        };
        ask_data(shared, lua, list.request(), move |shared, lua, reply| {
            let found = match reply {
                Ok(reply) => Ok(listed(shared, lua, player, list.read(reply))),
                Err(why) => {
                    warn(shared, "a player's subscriptions could not be listed", why);
                    Err(())
                }
            };
            tell(shared, player, call, found);
        });
    });
}

type Record = (
    SubscriptionId,
    Option<Subscription>,
    placewright_roles::Version,
);

fn listed(
    shared: &Shared,
    lua: &Lua,
    player: InstanceId,
    records: Vec<Record>,
) -> Vec<OwnSubscription> {
    let now_ms = shared.stores.unix_ms();
    let takes_payments = shared.market.server.checkout.borrow().is_some();
    let list = records.into_iter().filter_map(|(id, record, _)| {
        let found = sold(shared, lua, Goods::Subscription, id.item);
        let name = found.map(|found| found.name);
        let Some(record) = record else {
            return Some(OwnSubscription {
                id: id.item,
                name: name.unwrap_or_else(|| "A subscription".to_owned()),
                price: String::new(),
                stands: "How it stands cannot be read now.".to_owned(),
                can_cancel: false,
            });
        };
        let record = believed(shared, &id, record);
        if record.is_free(now_ms) {
            return None;
        }
        let price = record.price().map(|amount| format!("{amount} each month"));
        let mut stands = stands_in_short(&record, now_ms, &who(shared, player, &record));
        if let Some(by_hand) = by_hand(shared, &record.through).filter(|_| record.to_cancel) {
            stands = format!(
                "Not cancelled yet: this game tries whenever you play. Or cancel it {by_hand}."
            );
        }
        let may_cancel = record.may_charge() && !record.to_cancel;
        if record.may_charge() && !takes_payments {
            stands.push_str(" This game takes no payments now, so cancel it where you pay for it.");
        }
        Some(OwnSubscription {
            id: id.item,
            name: name.unwrap_or(record.name),
            price: price.unwrap_or_default(),
            stands,
            can_cancel: may_cancel && takes_payments,
        })
    });
    let mut list: Vec<_> = list.collect();
    list.sort_by(|a, b| (&a.name, a.id).cmp(&(&b.name, b.id)));
    list
}

/// How one that the player has, or may be charged for, stands.
fn stands_in_short(record: &Subscription, now_ms: u64, who: &str) -> String {
    let until = record.paid_until_ms().map(day_in_words);
    let until = until.unwrap_or_default();
    match record.renewal(now_ms) {
        _ if record.is_unheard(now_ms) => {
            format!("You had it until {until}. Go online to see whether it was renewed.")
        }
        Renewal::WillRenew => format!("Renews on {until}."),
        Renewal::Pending if record.failed => format!(
            "The last payment did not go through, and is tried again. You have it until {until}."
        ),
        Renewal::Pending => format!("The payment of {until} is due."),
        Renewal::WillNotRenew if !record.may_charge() => {
            format!("Cancelled. You have it until {until}.")
        }
        Renewal::WillNotRenew if record.to_cancel => {
            format!("Being cancelled. You have it until {until}.")
        }
        Renewal::WillNotRenew => {
            format!("Its payments are stopped for now. You have it until {until}.")
        }
        _ if record.to_cancel => "Being cancelled.".to_owned(),
        _ if is_paused(record) => format!("Paused in {who}. It goes on when the pause is over."),
        _ if !record.was_paid => "The first payment is on its way.".to_owned(),
        _ => "The last payment did not go through. It may be tried again until you cancel."
            .to_owned(),
    }
}

/// One word for each, with which of how many it is: none has one word, and so has a failure.
fn tell(shared: &Shared, player: InstanceId, call: u64, found: Result<Vec<OwnSubscription>, ()>) {
    if let Some(at) = shared.market.listing.answers.borrow_mut().get_mut(&player) {
        *at = now(shared) + ANSWERED;
    }
    if !is_here(shared, player) {
        return;
    }
    let call = call.to_string();
    let count = match &found {
        Ok(list) => list.len() as f32,
        Err(()) => -1.0,
    };
    let list = found.unwrap_or_default();
    if list.is_empty() {
        return say(
            shared,
            player,
            word(words::LISTED, [call], vec![0.0, count]),
        );
    }
    for (index, one) in list.into_iter().enumerate() {
        let can = f32::from(u8::from(one.can_cancel));
        let texts = [
            call.clone(),
            one.id.to_string(),
            one.name,
            one.price,
            one.stands,
        ];
        let numbers = vec![index as f32, count, can];
        say(shared, player, word(words::LISTED, texts, numbers));
    }
}

// ----- The client -----

/// Has the server asked which subscriptions the player has, as soon as it may be.
pub(super) fn want(shared: &Shared) {
    let mut asking = shared.market.listing.client.borrow_mut();
    asking.wanted = Some(asking.last_call + 1);
}

pub(super) fn step(shared: &Shared, player: InstanceId) {
    let now = now(shared);
    let call = {
        let mut asking = shared.market.listing.client.borrow_mut();
        if !std::mem::replace(&mut asking.begun, true) {
            asking.wanted = Some(1);
        }
        if asking.wanted.is_none() || now < asking.at {
            return;
        }
        asking.at = now + ASKED;
        asking.last_call += 1;
        asking.last_call
    };
    say(
        shared,
        player,
        word(words::LISTS, [call.to_string()], Vec::new()),
    );
}

/// The server has listed one of them, or said that there is none.
pub(super) fn hear(shared: &Shared, said: &Word) {
    let (text, number) = (|at| said.details.text(at), |at| said.details.number(at));
    let call: u64 = text(0).parse().unwrap_or(0);
    let mut asking = shared.market.listing.client.borrow_mut();
    if asking.wanted.is_none_or(|wanted| call < wanted) {
        return;
    }
    let (index, count) = (number(0), number(1));
    let known = if count < 1.0 {
        match count < 0.0 {
            true => OwnSubscriptions::Failed,
            false => OwnSubscriptions::Known(Vec::new()),
        }
    } else {
        if index == 0.0 {
            asking.coming.clear();
            asking.coming_of = call;
        }
        let Ok(id) = text(1).parse() else {
            return;
        };
        if asking.coming_of != call || asking.coming.len() as f32 != index {
            return;
        }
        asking.coming.push(OwnSubscription {
            id,
            name: text(2).to_owned(),
            price: text(3).to_owned(),
            stands: text(4).to_owned(),
            can_cancel: number(2) == 1.0,
        });
        if (asking.coming.len() as f32) < count {
            return;
        }
        OwnSubscriptions::Known(std::mem::take(&mut asking.coming))
    };
    asking.known = known;
    asking.wanted = None;
}

impl Runtime {
    /// Which subscriptions the local player has in this game, as the server last said. It is
    /// asked as the player joins, each time the host's menu opens and after each prompt.
    pub fn own_subscriptions(&self) -> OwnSubscriptions {
        self.shared.market.listing.client.borrow().known.clone()
    }

    /// Whether the local player has any, as far as is known: also while it is not known, so
    /// that nobody who has one looks for it in vain.
    pub fn may_have_subscriptions(&self) -> bool {
        let asking = self.shared.market.listing.client.borrow();
        !matches!(&asking.known, OwnSubscriptions::Known(list) if list.is_empty())
    }

    /// Has the server asked anew which subscriptions the local player has.
    pub fn ask_own_subscriptions(&self) {
        want(&self.shared);
    }

    /// The local player would cancel one of them: the server asks them whether they are sure,
    /// in the prompt a script would open.
    pub fn prompt_cancel(&self, subscription: i64) {
        if let Some(player) = local_player(&self.shared) {
            let texts = [Kind::Cancel.text().to_owned(), subscription.to_string()];
            say(&self.shared, player, word(words::PROMPT, texts, Vec::new()));
        }
    }
}
