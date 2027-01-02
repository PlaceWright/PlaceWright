//! The server's side: the prompts that are open, the orders players have made, and giving
//! what was paid for.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use mlua::Lua;
use placewright_core::word::Word;
use placewright_core::InstanceId;
use placewright_roles::{
    orders_of, pass_key, Begun, Bill, Checkout, DataError, DataReply, DataRequest, DataResult,
    Goods, Heard, ListKeys, Looked, Money, Offer, Order, OrderId, Outcome, Platform, Sale, Version,
    Write, LEDGER, UNPAID_MS,
};

use super::{finished, listing, receipts, say, subscriptions, word, words, End, Kind};
use crate::assets::details::{premium, sold, when_known, Sold};
use crate::remote::session::is_here;
use crate::runtime::{OutputLevel, Shared};
use crate::stores::{ask_data, has_data};

/// Seconds between questions about an order that a player waits for, and about any other:
/// a twentieth of how long it has been watched, within these. The provider is not asked
/// more often than that, and never twice at once.
pub(super) const WAITED: [f64; 2] = [3.0, 15.0];
pub(super) const UNWAITED: [f64; 2] = [15.0, 600.0];

/// Seconds until something is tried again that the data store could not do.
pub(super) const AGAIN: f64 = 20.0;

/// Seconds a prompt waits for its player to pay.
pub(super) const PATIENCE: f64 = 20.0 * 60.0;

/// The longest address a client may name for its player to come back to.
const LONGEST_BACK: usize = 300;

/// The most orders a player may have that are not paid. More are refused until some are
/// paid or are as old as [`UNPAID_MS`].
const MOST_UNPAID: usize = 20;

/// The most questions of one client that are answered at once.
const MOST_ASKED: usize = 16;

/// The longest word of a device's store for a purchase, and the most of one player that wait
/// to be looked at. Google Play's holds all that Google says of the purchase, signed: some 1300
/// bytes. One with the order has to fit in a word, of 8192.
const LONGEST_TOKEN: usize = 6000;
const MOST_HANDED: usize = 32;

/// How often a player's order is looked for that something was handed in for.
const MOST_TRIES: u32 = 4;

/// How often what one player hands in may turn out to be no purchase of theirs. After that
/// nothing more of it is asked after until they join again.
const MOST_REFUSED: u32 = 10;

/// A prompt a player has before it.
pub(super) struct Prompt {
    pub(super) number: u64,
    pub(super) kind: Kind,
    id: i64,
    /// The items of a bulk purchase.
    items: String,
    /// Whether the player asked for what it offers.
    pub(super) tried: bool,
    /// For a subscription: what it is, and whether there is something to ask for.
    pub(super) wanted: Option<subscriptions::Wanted>,
    pub(super) offered: bool,
    /// What is sold, for one that can be bought.
    pub(super) sold: Option<Sold>,
    /// How its player can pay for it.
    pub(super) offer: Option<Offer>,
    /// The order made for it, once the player wants it.
    order: Option<OrderId>,
}

/// An order of a player who is here.
pub(super) struct Open {
    pub(super) id: OrderId,
    pub(super) order: Order,
    player: InstanceId,
    /// Whether a request or `ProcessReceipt` is under way for it.
    pub(super) busy: bool,
    /// Whether it has been given or was given up, and is only to be removed.
    pub(super) given: bool,
    /// Its line in the history of sales, until that is written. The order is not removed
    /// before.
    line: Option<Sale>,
    /// The version it was last read or written at.
    version: Version,
    /// Whether the player has paid and the money is on its way.
    coming: bool,
    /// Whether the player's device was asked to finish the purchase with its store, and whether
    /// it says that it has.
    finishing: bool,
    finished: bool,
    since: f64,
    /// When it was last looked at, and when it is to be again.
    looked_at: f64,
    look_at: f64,
}

/// What a player's client says the store of its device gave for an order of theirs.
struct Handed {
    player: InstanceId,
    id: OrderId,
    token: String,
    /// How often the order was looked for, and when it may be again.
    tries: u32,
    at: f64,
}

/// An order whose payment the provider was asked to begin.
struct Beginning {
    order: Order,
    player: InstanceId,
    number: u64,
    version: Version,
}

#[derive(Default)]
pub(super) struct ServerState {
    pub(super) checkout: RefCell<Option<Box<dyn Checkout>>>,
    pub(super) prompts: RefCell<HashMap<InstanceId, Prompt>>,
    pub(super) orders: RefCell<Vec<Open>>,
    beginning: RefCell<HashMap<OrderId, Beginning>>,
    /// When each player's orders of before are to be asked for: never again, once they are.
    known: RefCell<HashMap<InstanceId, f64>>,
    asked: RefCell<HashMap<InstanceId, usize>>,
    /// What each player's client runs on, by its own word.
    pub(super) platforms: RefCell<HashMap<InstanceId, Platform>>,
    handed: RefCell<Vec<Handed>>,
    pub(super) refused: RefCell<HashMap<InstanceId, u32>>,
    last: Cell<u64>,
}

impl ServerState {
    pub(super) fn set_checkout(&self, checkout: Box<dyn Checkout>) {
        *self.checkout.borrow_mut() = Some(checkout);
    }

    pub(super) fn set_platform(&self, player: InstanceId, platform: Platform) {
        self.platforms.borrow_mut().insert(player, platform);
    }

    /// Forgets what is known of players who are not here.
    fn forget(&self, here: impl Fn(&InstanceId) -> bool) {
        self.prompts.borrow_mut().retain(|player, _| here(player));
        self.platforms.borrow_mut().retain(|player, _| here(player));
        self.known.borrow_mut().retain(|player, _| here(player));
        self.asked.borrow_mut().retain(|player, _| here(player));
        self.refused.borrow_mut().retain(|player, _| here(player));
        self.orders.borrow_mut().retain(|open| here(&open.player));
        self.handed.borrow_mut().retain(|one| here(&one.player));
    }
}

pub(super) fn now(shared: &Shared) -> f64 {
    shared.scheduler.borrow().time()
}

pub(super) fn user_of(shared: &Shared, player: InstanceId) -> i64 {
    shared.model.borrow().read(player).whole("UserId", 0)
}

pub(super) fn warn(shared: &Shared, what: &str, why: impl std::fmt::Display) {
    shared.emit(OutputLevel::Warn, &format!("{what}: {why}"));
}

// ----- What is owned -----

/// Finds whether a user owns a pass.
pub(super) fn owns(
    shared: &Rc<Shared>,
    lua: &Lua,
    user: i64,
    pass: i64,
    then: impl FnOnce(&Rc<Shared>, &Lua, Result<bool, String>) + 'static,
) {
    // A game with nowhere to keep it has sold nothing.
    if !has_data(shared) {
        return then(shared, lua, Ok(false));
    }
    let key = pass_key(shared.stores.game(), user, pass);
    ask_data(
        shared,
        lua,
        DataRequest::Get(key),
        move |shared, lua, reply| {
            let owns = match reply {
                Ok(DataReply::Got(found)) => Ok(found.is_some()),
                Ok(_) => Ok(false),
                Err(error) => Err(error.to_string()),
            };
            then(shared, lua, owns);
        },
    );
}

/// Answers a client that asks for a script of its own.
fn answer_owns(shared: &Rc<Shared>, lua: &Lua, player: InstanceId, said: &Word) {
    let call = said.details.text(0).to_owned();
    let reply = move |shared: &Shared, call: String, owns: Result<bool, String>| {
        let number = f32::from(u8::from(owns == Ok(true)));
        let why = owns.err().unwrap_or_default();
        say(
            shared,
            player,
            word(words::OWNED, [call, why], vec![number]),
        );
    };
    let ids = [1, 2].map(|at| said.details.text(at).parse::<i64>().ok());
    let [Some(user), Some(pass)] = ids else {
        return;
    };
    if !may_ask(shared, player) {
        let why = "too many calls of UserOwnsGamePassAsync at once";
        return reply(shared, call, Err(why.to_owned()));
    }
    owns(shared, lua, user, pass, move |shared, _, owns| {
        answered(shared, player);
        reply(shared, call, owns);
    });
}

/// Counts a question of a client's, if it has not too many that wait.
fn may_ask(shared: &Shared, player: InstanceId) -> bool {
    let mut asked = shared.market.server.asked.borrow_mut();
    let count = asked.entry(player).or_default();
    let may = *count < MOST_ASKED;
    *count += usize::from(may);
    may
}

fn answered(shared: &Shared, player: InstanceId) {
    if let Some(count) = shared.market.server.asked.borrow_mut().get_mut(&player) {
        *count = count.saturating_sub(1);
    }
}

/// Answers a client that asks whether its player has the subscription that stands for Roblox
/// Premium.
fn answer_member(shared: &Rc<Shared>, lua: &Lua, player: InstanceId, said: &Word) {
    let call = said.details.text(0).to_owned();
    if !may_ask(shared, player) {
        let why = "too many calls of GetRobloxSubscriptionDetailsAsync at once".to_owned();
        let texts = [call, why, String::new()];
        return say(shared, player, word(words::OWNED, texts, vec![0.0]));
    }
    subscriptions::member(shared, lua, player, move |shared, _, since| {
        answered(shared, player);
        let (since, why) = match since {
            Ok(since) => (since, String::new()),
            Err(error) => (None, crate::runtime::call::error_message(&error)),
        };
        let number = f32::from(u8::from(since.is_some()));
        let since = since.unwrap_or(0).to_string();
        let texts = [call, why, since];
        say(shared, player, word(words::OWNED, texts, vec![number]));
    });
}

// ----- Prompts -----

/// Prompts a player to buy something.
pub(super) fn prompt(shared: &Rc<Shared>, player: InstanceId, kind: Kind, id: i64, items: &str) {
    let state = &shared.market.server;
    let number = state.last.get() + 1;
    state.last.set(number);
    // One at a time, as on Roblox. In a runtime with no client there is nobody to ask.
    let alone = crate::remote::session::local_player(shared).is_some();
    if alone || state.prompts.borrow().contains_key(&player) {
        let end = End {
            kind,
            id,
            bought: false,
            tried: false,
            items,
        };
        return end_as(shared, player, 0, end, "");
    }
    let prompt = Prompt {
        number,
        kind,
        id,
        items: items.to_owned(),
        tried: false,
        wanted: None,
        offered: false,
        sold: None,
        offer: None,
        order: None,
    };
    state.prompts.borrow_mut().insert(player, prompt);
    let Some(lua) = shared.lua.try_upgrade() else {
        return;
    };
    when_known(shared, &lua, move |shared, lua| {
        if let Kind::Subscription | Kind::Cancel | Kind::Premium = kind {
            let item = match kind {
                Kind::Premium => premium(shared, lua).unwrap_or(0),
                _ => id,
            };
            return subscriptions::prompted(shared, lua, player, number, kind, item);
        }
        let Some(goods) = kind.goods() else {
            return show(shared, player, number, None, Err(NOT_SOLD));
        };
        let found = sold(shared, lua, goods, id);
        if goods == Goods::Product {
            return offer(shared, player, number, found);
        }
        let user = user_of(shared, player);
        owns(shared, lua, user, id, move |shared, _, owns| match owns {
            Ok(false) => offer(shared, player, number, found),
            Ok(true) => show(
                shared,
                player,
                number,
                found,
                Err("You already own this item."),
            ),
            Err(why) => {
                warn(shared, "a player could not be asked to buy a pass", why);
                show(shared, player, number, found, Err(SORRY));
            }
        });
    });
}

pub(super) const NOT_SOLD: &str = "This item is not for sale.";
pub(super) const SORRY: &str = "Something went wrong. You have not been charged.";
pub(super) const NOT_PAID: &str = "The payment did not go through. You have not been charged.";
const TOO_LATE: &str = "You have not paid yet. If you still do, what you pay for is yours.";
pub(super) const NO_SALES: &str = "Nothing can be bought in this game.";
pub(super) const COMING: &str =
    "Your payment is on its way. What you bought is given to you when it arrives.";

/// Offers what is sold, if it can be bought where the player is.
fn offer(shared: &Shared, player: InstanceId, number: u64, found: Option<Sold>) {
    let state = &shared.market.server;
    let item = {
        let prompts = state.prompts.borrow();
        let prompt = prompts.get(&player).filter(|one| one.number == number);
        prompt.and_then(|prompt| Some((prompt.kind.goods()?, prompt.id)))
    };
    let Some((goods, id)) = item else {
        return;
    };
    let has_price = found.as_ref().is_some_and(|found| found.price.is_some());
    let platform = state.platforms.borrow().get(&player).copied();
    let platform = platform.unwrap_or(Platform::Desktop);
    let checkout = state.checkout.borrow();
    let checkout = checkout.as_ref().filter(|_| has_data(shared));
    let here = format!("Nothing can be bought in this game {}.", platform.words());
    let offer = match checkout {
        _ if !has_price => Err(NOT_SOLD),
        None => Err(NO_SALES),
        Some(checkout) => checkout.offer(platform, goods, id).ok_or(&*here),
    };
    show(shared, player, number, found, offer);
}

/// Shows a prompt to its player: to be bought, or with why it cannot be.
fn show(
    shared: &Shared,
    player: InstanceId,
    number: u64,
    found: Option<Sold>,
    offer: Result<Offer, &str>,
) {
    let name = found.as_ref().map_or("", |found| &found.name);
    let price = found.as_ref().and_then(|found| found.price);
    let mut price = price.map_or_else(String::new, |(_, money)| money.to_string());
    let (offer, message) = match offer {
        Ok(offer) => (Some(offer), ""),
        Err(message) => (None, message),
    };
    let product = offer.as_ref().and_then(|offer| offer.product.clone());
    if product.is_some() {
        // The store of the player's device has a price of its own.
        price.clear();
    }
    let checkout = shared.market.server.checkout.borrow();
    let is_test = checkout.as_ref().is_some_and(|one| one.is_test());
    drop(checkout);
    let shows = Shows {
        name,
        price: &price,
        message,
        product: product.as_deref().unwrap_or_default(),
        is_test,
        ..Shows::default()
    };
    show_words(shared, player, number, shows);
    let mut prompts = shared.market.server.prompts.borrow_mut();
    if let Some(prompt) = prompts.get_mut(&player).filter(|one| one.number == number) {
        // With no message it can be bought.
        prompt.sold = found.filter(|_| offer.is_some());
        prompt.offer = offer;
    }
}

/// What a player is shown of a prompt.
#[derive(Clone, Copy, Default)]
pub(super) struct Shows<'a> {
    pub(super) name: &'a str,
    pub(super) price: &'a str,
    /// Why it cannot be bought, or there is nothing to do; empty for what can.
    pub(super) message: &'a str,
    /// What the store of the player's device calls it.
    pub(super) product: &'a str,
    /// What the player is to know before they agree.
    pub(super) note: &'a str,
    pub(super) is_test: bool,
    /// Whether what the message tells of can be cancelled.
    pub(super) can_cancel: bool,
}

pub(super) fn show_words(shared: &Shared, player: InstanceId, number: u64, shows: Shows) {
    let of = {
        let prompts = shared.market.server.prompts.borrow();
        let prompt = prompts.get(&player).filter(|one| one.number == number);
        prompt.map(|one| (one.kind, one.id, one.items.clone()))
    };
    let Some((kind, id, items)) = of else {
        return;
    };
    let note = match kind {
        Kind::Bulk => &items,
        _ => shows.note,
    };
    let texts = [
        number.to_string(),
        kind.text().to_owned(),
        id.to_string(),
        shows.name.to_owned(),
        shows.price.to_owned(),
        shows.message.to_owned(),
        shows.product.to_owned(),
        note.to_owned(),
    ];
    let flags = [shows.is_test, shows.can_cancel].map(|is| f32::from(u8::from(is)));
    say(shared, player, word(words::SHOW, texts, flags.to_vec()));
}

/// Tells the scripts of both sides how a prompt ended, and its player why one did not end
/// well.
fn end_as(shared: &Shared, player: InstanceId, number: u64, end: End, why: &str) {
    let texts = [
        number.to_string(),
        end.kind.text().to_owned(),
        end.id.to_string(),
        why.to_owned(),
        end.items.to_owned(),
    ];
    let flags = [end.bought, end.tried].map(|is| f32::from(u8::from(is)));
    say(shared, player, word(words::DONE, texts, flags.to_vec()));
    finished(shared, player, end);
}

impl Prompt {
    fn end(&self, bought: bool) -> End<'_> {
        End {
            kind: self.kind,
            id: self.id,
            bought,
            tried: self.tried,
            items: &self.items,
        }
    }
}

/// Ends a prompt, if it is still open.
pub(super) fn end_prompt(
    shared: &Shared,
    player: InstanceId,
    number: u64,
    bought: bool,
    why: &str,
) {
    let prompt = {
        let mut prompts = shared.market.server.prompts.borrow_mut();
        match prompts.get(&player) {
            Some(prompt) if prompt.number == number => prompts.remove(&player),
            _ => None,
        }
    };
    if let Some(prompt) = prompt {
        end_as(shared, player, number, prompt.end(bought), why);
    }
}

/// Ends the prompt an order was made for, if it is still open.
fn end_of(shared: &Shared, player: InstanceId, id: &OrderId, bought: bool, why: &str) {
    let prompt = {
        let mut prompts = shared.market.server.prompts.borrow_mut();
        match prompts.get(&player) {
            Some(prompt) if prompt.order.as_ref() == Some(id) => prompts.remove(&player),
            _ => None,
        }
    };
    if let Some(prompt) = prompt {
        end_as(shared, player, prompt.number, prompt.end(bought), why);
    }
}

/// Hears a player's client.
pub(super) fn hear(shared: &Rc<Shared>, lua: &Lua, player: InstanceId, said: &Word) {
    if !is_here(shared, player) {
        return;
    }
    let number: u64 = said.details.text(0).parse().unwrap_or(0);
    let state = &shared.market.server;
    let is_open = || {
        let prompts = state.prompts.borrow();
        prompts.get(&player).is_some_and(|one| one.number == number)
    };
    match said.what {
        words::PROMPT => {
            let id = said.details.text(1).parse();
            if let (Some(kind), Ok(id)) = (Kind::read(said.details.text(0)), id) {
                // One server scripts alone may ask for.
                if kind != Kind::Bulk {
                    prompt(shared, player, kind, id, "");
                }
            }
        }
        words::BUY if is_open() => buy(shared, lua, player, number, said.details.text(1)),
        words::CLOSE if is_open() => {
            // An order that was made stays, and is given if it is paid after all.
            let closed = state.prompts.borrow_mut().remove(&player);
            if let Some(closed) = closed {
                finished(shared, player, closed.end(false));
            }
        }
        words::CANCEL if is_open() => {
            let closed = state.prompts.borrow_mut().remove(&player);
            if let Some(closed) = closed {
                finished(shared, player, closed.end(false));
                if let Some(item) = closed.wanted.map(|wanted| wanted.item()) {
                    prompt(shared, player, Kind::Cancel, item, "");
                }
            }
        }
        words::LISTS => listing::answer(shared, lua, player, said),
        words::MEMBER => answer_member(shared, lua, player, said),
        words::OWNS => answer_owns(shared, lua, player, said),
        words::HANDS => {
            let (order, token) = (said.details.text(0), said.details.text(1));
            if may_hand_in(shared, player, token)
                && !subscriptions::hand_in(shared, lua, player, order, purchase_of(token))
            {
                hand_in(shared, player, order, token);
            }
        }
        words::LEFT => left_store(shared, player, said.details.text(0)),
        words::FINISHED => finished_in_store(shared, player, said.details.text(0)),
        _ => {}
    }
}

// ----- Orders -----

/// Tells a player that what it wanted could not be begun.
pub(super) fn refuse(shared: &Shared, player: InstanceId, number: u64, why: &str) {
    let texts = [number.to_string(), why.to_owned()];
    say(shared, player, word(words::FAILED, texts, Vec::new()));
}

/// The player wants what it was offered: writes the order, then begins its payment.
/// `back` is where the player's browser goes once they are done on the provider's page.
fn buy(shared: &Rc<Shared>, lua: &Lua, player: InstanceId, number: u64, back: &str) {
    let state = &shared.market.server;
    // It is only ever opened by the player's own browser: a page of the game's, or a port
    // of their own machine.
    let ours = back.starts_with("https://") || back.starts_with("http://127.0.0.1:");
    let plain = back.len() <= LONGEST_BACK && back.bytes().all(|byte| byte.is_ascii_graphic());
    let back = (ours && plain).then(|| back.to_owned());
    let is_subscription = {
        let prompts = state.prompts.borrow();
        prompts.get(&player).is_some_and(|one| one.wanted.is_some())
    };
    if is_subscription {
        return subscriptions::wants(shared, lua, player, number, back);
    }
    let unpaid = {
        let orders = state.orders.borrow();
        let own = orders.iter().filter(|open| open.player == player);
        own.filter(|open| open.order.paid.is_none()).count()
    };
    let bill = {
        let mut prompts = state.prompts.borrow_mut();
        let mut checkout = state.checkout.borrow_mut();
        let prompt = prompts.get_mut(&player).filter(|one| one.order.is_none());
        let (Some(prompt), Some(checkout)) = (prompt, checkout.as_mut()) else {
            return;
        };
        let sold = prompt.sold.as_ref();
        let sold = sold.and_then(|sold| Some((sold.name.clone(), sold.price?)));
        let (Some((name, (robux, amount))), Some(goods), Some(offer)) =
            (sold, prompt.kind.goods(), prompt.offer.clone())
        else {
            return;
        };
        if unpaid >= MOST_UNPAID {
            let why = "You have too many purchases that are not paid. Try again later.";
            return refuse(shared, player, number, why);
        }
        let id = OrderId {
            game: shared.stores.game(),
            user: user_of(shared, player),
            unique: checkout.unique(),
        };
        prompt.order = Some(id.clone());
        prompt.tried = true;
        let place = {
            let model = shared.model.borrow();
            model.read(model.root()).whole("PlaceId", 0)
        };
        let order = Order {
            goods,
            item: prompt.id,
            robux,
            through: offer.through.clone(),
            amount: offer.product.is_none().then_some(amount),
            place: u64::try_from(place).unwrap_or(0),
            made_ms: shared.stores.unix_ms(),
            begun: None,
            token: None,
            paid: None,
        };
        let bill = Bill {
            through: offer.through,
            order: id,
            goods,
            item: prompt.id,
            name,
            amount,
            back,
        };
        (bill, order)
    };
    let (bill, order) = bill;
    let write = write_order(shared, &bill.order, &order, None);
    ask_data(shared, lua, write, move |shared, _, reply| {
        let version = match reply {
            Ok(DataReply::Stored(version, _)) => version,
            other => {
                let why = failure(other);
                warn(shared, "a player's order could not be written", why);
                return refuse(shared, player, number, SORRY);
            }
        };
        let state = &shared.market.server;
        let begins = Beginning {
            order,
            player,
            number,
            version,
        };
        let mut beginning = state.beginning.borrow_mut();
        beginning.insert(bill.order.clone(), begins);
        if let Some(checkout) = state.checkout.borrow_mut().as_mut() {
            checkout.begin(&bill);
        }
    });
}

/// The provider has begun a payment, or not. Its name for the payment is written down
/// before the player is shown where to pay, so a payment that can be made is always found
/// again.
fn begun(shared: &Rc<Shared>, lua: &Lua, id: OrderId, said: Result<Begun, String>) {
    let Some(said) = subscriptions::begun(shared, lua, &id, said) else {
        return;
    };
    let state = &shared.market.server;
    let Some(begins) = state.beginning.borrow_mut().remove(&id) else {
        return;
    };
    let Beginning {
        mut order,
        player,
        number,
        version,
    } = begins;
    // Closed meanwhile: the player was never shown where to pay.
    let is_wanted = {
        let prompts = state.prompts.borrow();
        prompts.get(&player).is_some_and(|one| one.number == number)
    };
    let pays = match said {
        Ok(_) if !is_wanted => return remove(shared, lua, &id),
        Ok(Begun::Page { address, payment }) if !order.is_in_store() => {
            order.begun = Some(payment);
            let texts = [number.to_string(), address];
            Some(word(words::PAY, texts, Vec::new()))
        }
        Ok(Begun::Store { product, account }) if order.is_in_store() => {
            order.begun = Some(product.clone());
            let texts = [number.to_string(), id.unique.clone(), product, account];
            Some(word(words::STORE, texts, Vec::new()))
        }
        Ok(Begun::Paid) => {
            order.paid = Some("test".to_owned());
            None
        }
        other => {
            let why = other.err();
            let why = why.unwrap_or_else(|| "it is not the way that was offered".to_owned());
            warn(shared, "a player's payment could not begin", why);
            remove(shared, lua, &id);
            return refuse(shared, player, number, SORRY);
        }
    };
    let write = write_order(shared, &id, &order, Some(version));
    ask_data(shared, lua, write, move |shared, lua, reply| {
        let version = match reply {
            Ok(DataReply::Stored(version, _)) => version,
            // It stays as it was written, and is of no harm: nobody was shown where to pay.
            other => {
                let why = failure(other);
                warn(shared, "a player's order could not be written", why);
                return refuse(shared, player, number, SORRY);
            }
        };
        watch(shared, player, &id, order, version);
        match pays {
            Some(word) => say(shared, player, word),
            None => paid(shared, lua, &id),
        }
    });
}

pub(super) fn failure(reply: DataResult) -> String {
    match reply {
        Err(error) => error.to_string(),
        Ok(_) => "the data store gave another answer".to_owned(),
    }
}

/// The write of an order at the version it was read at, or of a new one.
fn write_order(
    shared: &Shared,
    id: &OrderId,
    order: &Order,
    expected: Option<Version>,
) -> DataRequest {
    DataRequest::WriteIf {
        key: id.key(),
        expected,
        write: Write {
            user_ids: vec![id.user],
            ..Write::new(order.write(), shared.stores.unix_ms())
        },
    }
}

/// Keeps an order of a player who is here as it was last read or written, to look at it
/// from now on.
fn watch(shared: &Shared, player: InstanceId, id: &OrderId, order: Order, version: Version) {
    let mut orders = shared.market.server.orders.borrow_mut();
    if let Some(open) = orders.iter_mut().find(|open| open.id == *id) {
        open.order = order;
        open.version = version;
        return;
    }
    let now = now(shared);
    orders.push(Open {
        id: id.clone(),
        order,
        player,
        busy: false,
        given: false,
        line: None,
        version,
        coming: false,
        finishing: false,
        finished: false,
        since: now,
        looked_at: now,
        look_at: now + WAITED[0],
    });
}

/// Changes an order that is watched.
pub(super) fn with_order(shared: &Shared, id: &OrderId, change: impl FnOnce(&mut Open)) {
    let mut orders = shared.market.server.orders.borrow_mut();
    if let Some(open) = orders.iter_mut().find(|open| open.id == *id) {
        change(open);
    }
}

fn remove(shared: &Rc<Shared>, lua: &Lua, id: &OrderId) {
    let request = DataRequest::Remove {
        key: id.key(),
        now_ms: shared.stores.unix_ms(),
    };
    let id = id.clone();
    ask_data(shared, lua, request, move |shared, _, reply| match reply {
        Ok(_) => {
            let mut orders = shared.market.server.orders.borrow_mut();
            orders.retain(|open| open.id != id);
        }
        // Tried again when it is next looked at.
        Err(error) => {
            warn(
                shared,
                "an order that is done with could not be removed",
                error,
            );
            with_order(shared, &id, |open| open.busy = false);
        }
    });
}

/// What an order is for has been given: it is no longer kept.
pub(super) fn given(shared: &Rc<Shared>, lua: &Lua, id: &OrderId, order: &Order) {
    close(shared, lua, id, order, Outcome::Given);
}

/// An order is done with: writes its line in the history of sales, then removes it.
fn close(shared: &Rc<Shared>, lua: &Lua, id: &OrderId, order: &Order, outcome: Outcome) {
    let checkout = shared.market.server.checkout.borrow();
    let is_test = checkout.as_ref().is_some_and(|one| one.is_test());
    drop(checkout);
    // Nobody was charged in a test, so it is no sale.
    let line = (!is_test).then(|| {
        let name = sold(shared, lua, order.goods, order.item).map(|sold| sold.name);
        Sale::of(id, order, name, outcome, shared.stores.unix_ms())
    });
    with_order(shared, id, |open| {
        open.given = true;
        open.busy = true;
        open.line.clone_from(&line);
    });
    finish(shared, lua, id, line);
}

/// Writes the line of an order that is done with, if it has one to write, and removes the
/// order. A server that stops in between leaves the order, and the next finds the line.
fn finish(shared: &Rc<Shared>, lua: &Lua, id: &OrderId, line: Option<Sale>) {
    match line {
        Some(line) => write_line(shared, lua, line, None),
        None => remove(shared, lua, id),
    }
}

fn write_line(shared: &Rc<Shared>, lua: &Lua, line: Sale, expected: Option<Version>) {
    let request = line.request(expected);
    ask_data(
        shared,
        lua,
        request,
        move |shared, lua, reply| match reply {
            Err(DataError::Conflict(Some(there))) if line.over(&there) => {
                write_line(shared, lua, line, Some(there.version));
            }
            // It may be there from a server that stopped before it removed the order.
            Ok(_) | Err(DataError::Conflict(Some(_))) => {
                with_order(shared, &line.id, |open| open.line = None);
                remove(shared, lua, &line.id);
            }
            // Tried again when the order is next looked at.
            Err(error) => {
                warn(shared, "a sale could not be written down yet", error);
                with_order(shared, &line.id, |open| open.busy = false);
            }
        },
    );
}

/// An order is found to be paid: gives what it is for.
fn paid(shared: &Rc<Shared>, lua: &Lua, id: &OrderId) {
    let found = {
        let orders = shared.market.server.orders.borrow();
        let open = orders.iter().find(|open| open.id == *id);
        open.map(|open| (open.player, open.order.clone()))
    };
    let Some((player, order)) = found else {
        return;
    };
    match order.goods {
        Goods::Product => {
            end_of(shared, player, id, true, "");
            // Those that were not taken before are offered again with it.
            receipts::give(shared, lua, id.user);
        }
        Goods::Pass => {
            with_order(shared, id, |open| open.busy = true);
            let key = pass_key(id.game, id.user, order.item);
            let write = Write {
                user_ids: vec![id.user],
                ..Write::new(id.unique.clone(), shared.stores.unix_ms())
            };
            let id = id.clone();
            let request = DataRequest::Set(key, write);
            ask_data(
                shared,
                lua,
                request,
                move |shared, lua, reply| match reply {
                    Ok(_) => {
                        end_of(shared, player, &id, true, "");
                        given(shared, lua, &id, &order);
                    }
                    Err(error) => {
                        warn(shared, "a pass that is paid could not be given yet", error);
                        with_order(shared, &id, |open| open.busy = false);
                    }
                },
            );
        }
        // A subscription is no order: see `subscriptions`.
        Goods::Subscription => {}
    }
}

/// Asks for what players who have come ordered before, and looks at the orders of those
/// who are here.
pub(super) fn step(shared: &Rc<Shared>, lua: &Lua) {
    let state = &shared.market.server;
    if state.checkout.borrow().is_none() || !has_data(shared) {
        // The prompts of players who left are forgotten all the same.
        state.forget(|player| is_here(shared, *player));
        shared
            .market
            .listing
            .forget(|player| is_here(shared, *player));
        if has_data(shared) {
            let players = shared.players.borrow().players().to_vec();
            subscriptions::step(shared, lua, &players);
        }
        return;
    }
    let players = shared.players.borrow().players().to_vec();
    let here = |player: &InstanceId| players.contains(player);
    state.forget(here);
    shared.market.listing.forget(here);
    // Taken out first: what is heard may ask again.
    let heard = {
        let mut checkout = state.checkout.borrow_mut();
        checkout.as_mut().map(|checkout| checkout.poll())
    };
    for one in heard.unwrap_or_default() {
        match one {
            Heard::Begun(id, said) => begun(shared, lua, id, said),
            Heard::Looked(id, said) => looked(shared, lua, id, said),
            Heard::Tended(id, unique, said) => {
                subscriptions::tended(shared, lua, &id, &unique, &said);
            }
        }
    }
    subscriptions::step(shared, lua, &players);
    let now = now(shared);
    for player in &players {
        let asked = state.known.borrow().get(player).copied();
        if asked.is_none_or(|at| at <= now) {
            state.known.borrow_mut().insert(*player, f64::INFINITY);
            ask_orders(shared, lua, *player);
        }
    }
    take_handed(shared, lua);
    let due: Vec<_> = {
        let waited: HashSet<_> = {
            let prompts = state.prompts.borrow();
            prompts
                .values()
                .filter_map(|one| one.order.clone())
                .collect()
        };
        let mut orders = state.orders.borrow_mut();
        let due = orders.iter_mut().filter(|open| {
            // One paid waits for its receipt to be taken, which is not tried by the clock.
            let waits = open.order.paid.is_none() || open.given || is_pass(open);
            !open.busy && waits && open.look_at <= now
        });
        due.map(|open| {
            let [least, most] = match waited.contains(&open.id) && !open.coming {
                true => WAITED,
                false => UNWAITED,
            };
            open.looked_at = now;
            open.look_at = now + ((now - open.since) / 20.0).clamp(least, most);
            open.busy = true;
            (open.id.clone(), open.player, open.given, open.line.clone())
        })
        .collect()
    };
    let late: Vec<_> = {
        let orders = state.orders.borrow();
        let late = orders.iter().filter(|open| {
            open.order.paid.is_none() && !open.coming && now - open.since > PATIENCE
        });
        late.map(|open| (open.player, open.id.clone())).collect()
    };
    for (player, id) in late {
        end_of(shared, player, &id, false, TOO_LATE);
    }
    for (id, player, is_given, line) in due {
        if is_given {
            finish(shared, lua, &id, line);
        } else {
            look(shared, lua, player, id);
        }
    }
}

// ----- What the store of a player's device gave -----

/// Whether what a player's client hands in may be a word of a store's at all, and it has not
/// handed in too much that was none.
fn may_hand_in(shared: &Shared, player: InstanceId, token: &str) -> bool {
    let refused = shared.market.server.refused.borrow();
    (1..=LONGEST_TOKEN).contains(&token.len())
        && token.bytes().all(|byte| byte.is_ascii_graphic())
        && refused.get(&player).copied().unwrap_or(0) < MOST_REFUSED
}

/// Keeps what a player's client handed in for an order, to be written to it. It is only
/// what the provider is asked after: anything at all may be handed in.
fn hand_in(shared: &Shared, player: InstanceId, unique: &str, token: &str) {
    let state = &shared.market.server;
    let id = format!(
        "{}/{}/{unique}",
        shared.stores.game().0,
        user_of(shared, player)
    );
    let Some(id) = OrderId::parse(&id) else {
        return;
    };
    let mut handed = state.handed.borrow_mut();
    let waiting = handed.iter().filter(|one| one.player == player).count();
    let known = (handed.iter()).any(|one| one.id == id && one.token == token);
    // One that is not kept is handed in again when the player next joins.
    if !known && waiting < MOST_HANDED {
        handed.push(Handed {
            player,
            id,
            token: token.to_owned(),
            tries: 0,
            at: 0.0,
        });
    }
}

/// What names the purchase in what was handed in for it: all that is before a comma.
fn purchase_of(token: &str) -> &str {
    token
        .split_once(',')
        .map_or(token, |(purchase, _)| purchase)
}

/// Writes what was handed in to the orders it is for. It is written before the provider is
/// asked, which may finish the purchase as it answers: the device then no longer knows of
/// it, and only the order does.
fn take_handed(shared: &Rc<Shared>, lua: &Lua) {
    let state = &shared.market.server;
    let now = now(shared);
    for mut one in state.handed.take() {
        let waits = one.at > now || state.beginning.borrow().contains_key(&one.id);
        let found = {
            let orders = state.orders.borrow();
            let open = orders.iter().find(|open| open.id == one.id);
            open.map(|open| {
                let over = open.given || open.order.paid.is_some();
                let order = open.order.clone();
                (open.busy, over, open.looked_at, order, open.version)
            })
        };
        match found {
            _ if waits => state.handed.borrow_mut().push(one),
            Some((true, ..)) => state.handed.borrow_mut().push(one),
            Some((_, over, looked_at, mut order, version)) => {
                if over || !order.is_in_store() {
                    continue;
                }
                if let Some(had) = &order.token {
                    // Handed in again, as when a payment that took its time has come. What is
                    // another stays out until the first is refused.
                    let again = looked_at + WAITED[0];
                    if *had == one.token {
                        with_order(shared, &one.id, |open| {
                            open.look_at = open.look_at.min(again);
                        });
                        continue;
                    }
                    if purchase_of(had) != purchase_of(&one.token) {
                        continue;
                    }
                    // The same one, of which the store now says something else.
                    if again > now {
                        one.at = again;
                        state.handed.borrow_mut().push(one);
                        continue;
                    }
                }
                order.token = Some(one.token.clone());
                with_order(shared, &one.id, |open| open.busy = true);
                let write = write_order(shared, &one.id, &order, Some(version));
                ask_data(shared, lua, write, move |shared, _, reply| {
                    let stored = match reply {
                        Ok(DataReply::Stored(version, _)) => {
                            watch(shared, one.player, &one.id, order, version);
                            true
                        }
                        other => {
                            let why = failure(other);
                            warn(shared, "what a player bought could not be written", why);
                            false
                        }
                    };
                    let at = self::now(shared);
                    with_order(shared, &one.id, |open| {
                        open.busy = false;
                        open.look_at = at;
                    });
                    if !stored {
                        one.at = at + AGAIN;
                        shared.market.server.handed.borrow_mut().push(one);
                    }
                });
            }
            None if one.tries >= MOST_TRIES => {
                let what = format!("user {} handed in a purchase", one.id.user);
                warn(shared, &what, "they have no such order");
            }
            None => {
                find(shared, lua, one.player, one.id.clone());
                one.at = now + if one.tries == 0 { 1.0 } else { AGAIN };
                one.tries += 1;
                state.handed.borrow_mut().push(one);
            }
        }
    }
}

/// The player closed the store of their device with nothing bought: the order is of no more
/// use, unless something was handed in for it.
fn left_store(shared: &Shared, player: InstanceId, unique: &str) {
    let state = &shared.market.server;
    let handed = state.handed.borrow();
    let now = now(shared);
    let mut orders = state.orders.borrow_mut();
    let own = |open: &&mut Open| open.player == player && open.id.unique == unique;
    if let Some(open) = orders.iter_mut().find(own) {
        let order = &open.order;
        let is_empty = order.is_in_store() && order.token.is_none() && order.paid.is_none();
        if is_empty && !handed.iter().any(|one| one.id == open.id) {
            open.given = true;
            open.look_at = now;
        }
    }
}

/// The player's device says that it has finished a purchase with its store, which counts if it
/// was asked to. The provider is asked once more.
fn finished_in_store(shared: &Shared, player: InstanceId, unique: &str) {
    let now = now(shared);
    let mut orders = shared.market.server.orders.borrow_mut();
    let own = |open: &&mut Open| open.player == player && open.id.unique == unique;
    if let Some(open) = orders.iter_mut().find(own).filter(|open| open.finishing) {
        open.finishing = false;
        open.finished = true;
        open.look_at = now;
    }
}

fn is_pass(open: &Open) -> bool {
    open.order.goods == Goods::Pass
}

/// Asks for the orders a player who has just come made before.
fn ask_orders(shared: &Rc<Shared>, lua: &Lua, player: InstanceId) {
    let user = user_of(shared, player);
    let (scope, prefix) = orders_of(user);
    let list = DataRequest::ListKeys(ListKeys {
        game: shared.stores.game(),
        ordered: false,
        store: LEDGER.to_owned(),
        scope: Some(scope.to_owned()),
        prefix,
        after: None,
        limit: 100,
        exclude_deleted: true,
        now_ms: shared.stores.unix_ms(),
    });
    ask_data(shared, lua, list, move |shared, lua, reply| match reply {
        Ok(DataReply::Keys(keys)) => {
            let game = shared.stores.game();
            for id in keys.iter().filter_map(|key| OrderId::of_key(game, key)) {
                find(shared, lua, player, id);
            }
        }
        other => {
            let why = failure(other);
            warn(shared, "a player's orders could not be read", why);
            let again = now(shared) + AGAIN;
            let mut known = shared.market.server.known.borrow_mut();
            known.insert(player, again);
        }
    });
}

/// Looks at an order that is not watched yet. Two may look for the same one at once, as when
/// it is among the player's orders and their device hands something in for it. The second
/// finds it watched and lets it be: what is under way for it would be done twice.
fn find(shared: &Rc<Shared>, lua: &Lua, player: InstanceId, id: OrderId) {
    read(shared, lua, player, id, false);
}

/// Looks at an order that is watched, and is busy for it.
fn look(shared: &Rc<Shared>, lua: &Lua, player: InstanceId, id: OrderId) {
    read(shared, lua, player, id, true);
}

/// Reads an order, gives what it is for if it is paid, and otherwise asks the provider how
/// its payment stands.
fn read(shared: &Rc<Shared>, lua: &Lua, player: InstanceId, id: OrderId, is_watched: bool) {
    ask_data(
        shared,
        lua,
        DataRequest::Get(id.key()),
        move |shared, lua, reply| {
            let orders = shared.market.server.orders.borrow();
            let known = orders.iter().any(|open| open.id == id);
            drop(orders);
            if known && !is_watched {
                return;
            }
            with_order(shared, &id, |open| open.busy = false);
            let entry = match reply {
                Ok(DataReply::Got(Some(entry))) => entry,
                Ok(_) => {
                    // Given by the server the player was on before.
                    let mut orders = shared.market.server.orders.borrow_mut();
                    return orders.retain(|open| open.id != id);
                }
                Err(error) => return warn(shared, "a player's order could not be read", error),
            };
            let Some(order) = Order::read(&entry.value).filter(|_| is_here(shared, player)) else {
                return;
            };
            watch(shared, player, &id, order.clone(), entry.version);
            if order.paid.is_some() {
                return paid(shared, lua, &id);
            }
            with_order(shared, &id, |open| open.busy = true);
            if order.begun.is_none() {
                // Its server stopped before the player was shown where to pay.
                return remove(shared, lua, &id);
            }
            if order.is_in_store() && order.token.is_none() {
                // There is nothing to ask the store by until the player's device hands it in.
                return looked(shared, lua, id, Looked::Waiting);
            }
            let mut checkout = shared.market.server.checkout.borrow_mut();
            if let Some(checkout) = checkout.as_mut() {
                checkout.look(&id, &order);
            }
        },
    );
}

/// The provider has said how an order's payment stands. One whose player has left is read
/// again, and asked after again, when they next join.
fn looked(shared: &Rc<Shared>, lua: &Lua, id: OrderId, said: Looked) {
    let found = {
        let orders = shared.market.server.orders.borrow();
        let open = orders.iter().find(|open| open.id == id);
        open.map(|open| {
            let order = open.order.clone();
            (open.player, order, open.version, open.finished)
        })
    };
    let Some((player, mut order, version, finished)) = found else {
        return;
    };
    let said = match said {
        Looked::ToFinish { receipt } if finished => Looked::Paid {
            amount: None,
            receipt,
            is_test: false,
        },
        said => said,
    };
    let rest = || with_order(shared, &id, |open| open.busy = false);
    let over = |why: &str, order: Option<&Order>| {
        warn(shared, &format!("the order {id} is not paid"), why);
        match order {
            Some(order) => close(shared, lua, &id, order, Outcome::Declined(why.to_owned())),
            None => remove(shared, lua, &id),
        }
        end_of(shared, player, &id, false, NOT_PAID);
    };
    match said {
        Looked::Waiting => {
            let age = shared.stores.unix_ms().saturating_sub(order.made_ms);
            if age > UNPAID_MS {
                // Nobody tried to pay, so nothing was declined.
                return over("nobody paid it in time", None);
            }
            rest();
        }
        Looked::Coming => {
            with_order(shared, &id, |open| {
                open.busy = false;
                open.coming = true;
            });
            end_of(shared, player, &id, false, COMING);
        }
        Looked::Unknown(why) => {
            warn(
                shared,
                &format!("the order {id} cannot be asked after"),
                why,
            );
            rest();
        }
        Looked::Over(why) => over(&why, Some(&order)),
        Looked::NotIts(why) => {
            let what = format!("what was handed in for the order {id} is refused");
            warn(shared, &what, why);
            let refused = &shared.market.server.refused;
            *refused.borrow_mut().entry(player).or_default() += 1;
            order.token = None;
            let write = write_order(shared, &id, &order, Some(version));
            end_of(shared, player, &id, false, NOT_PAID);
            ask_data(shared, lua, write, move |shared, _, reply| {
                if let Ok(DataReply::Stored(version, _)) = reply {
                    watch(shared, player, &id, order, version);
                }
                with_order(shared, &id, |open| {
                    open.busy = false;
                    open.coming = false;
                    open.finishing = false;
                    open.finished = false;
                });
            });
        }
        // The order has the token, so a server that stops now is told the same again, and has
        // the device finish it again.
        Looked::ToFinish { .. } => {
            let token = order.token.unwrap_or_default();
            let texts = [id.unique.clone(), token];
            say(shared, player, word(words::FINISH, texts, Vec::new()));
            with_order(shared, &id, |open| {
                open.busy = false;
                open.coming = false;
                open.finishing = true;
            });
        }
        Looked::Paid {
            amount,
            receipt,
            is_test,
        } => {
            if let Some(owed) = order.amount {
                let is_all = |amount: &Money| {
                    amount.currency() == owed.currency() && amount.parts >= owed.parts
                };
                if !amount.as_ref().is_some_and(is_all) {
                    let was = amount.map_or_else(|| "nothing".to_owned(), |was| was.to_string());
                    let why = format!("{was} was paid of {owed}");
                    order.paid = Some(receipt);
                    return over(&why, Some(&order));
                }
            }
            order.paid = Some(receipt);
            let write = write_order(shared, &id, &order, Some(version));
            ask_data(shared, lua, write, move |shared, lua, reply| match reply {
                Ok(DataReply::Stored(version, _)) => {
                    watch(shared, player, &id, order, version);
                    with_order(shared, &id, |open| open.busy = false);
                    if is_test {
                        let what = format!("the order {id} is a test: nobody paid real money");
                        shared.emit(OutputLevel::Print, &what);
                    }
                    paid(shared, lua, &id);
                }
                // The provider says the same when it is asked again.
                other => {
                    let why = failure(other);
                    warn(shared, "an order that is paid could not be marked so", why);
                    with_order(shared, &id, |open| open.busy = false);
                }
            });
        }
    }
}
