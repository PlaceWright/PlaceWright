//! The client's side: what the player is shown of a prompt, and what the player does.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use mlua::{Lua, Thread, Value as LuaValue};
use placewright_core::word::Word;
use placewright_core::InstanceId;
use placewright_roles::{DeviceStore, StoreSaid, StoreSale};

use super::{finished, listing, member_table, say, word, words, End, Kind};
use crate::remote::session::local_player;
use crate::runtime::call::fail;
use crate::runtime::services::settle;
use crate::runtime::{OutputLevel, Runtime, Shared};

/// How far a prompt has come.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShopState {
    /// The store of the device is asked what it costs.
    Pricing,
    /// It can be bought.
    Offered,
    /// There is only something to read.
    Told(String),
    /// The server is asked to begin the payment.
    Asked,
    /// The player pays, on a page of the provider's or in the store of their device; the
    /// server says when it is done.
    Paying,
    Bought,
    /// It is over and was not bought: why.
    Ended(String),
}

/// What a player is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShopKind {
    /// To buy something once.
    Buy,
    /// To pay for something each month.
    Subscribe,
    /// To have a subscription not renewed.
    Cancel,
}

/// What a player is asked to buy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShopPrompt {
    /// Tells one prompt from the next.
    pub number: u64,
    pub asks: ShopKind,
    pub name: String,
    /// The price in real money, as `$3.00`; empty for what is not for sale.
    pub price: String,
    /// What the player is to know before they agree to a subscription, or to its end.
    pub note: String,
    /// Whether they have what is told of, and may cancel it.
    pub can_cancel: bool,
    /// Whether nobody is charged.
    pub is_test: bool,
    /// Whether the player pays in the store of their device, and not on a page.
    pub in_store: bool,
    pub state: ShopState,
}

struct Shown {
    prompt: ShopPrompt,
    /// The page to pay on, once the server has said it.
    page: Option<String>,
    /// What the store of the device calls it, and the order it was asked to sell it for.
    product: String,
    order: Option<String>,
    kind: Kind,
    id: i64,
    /// Whether the player asked for it.
    tried: bool,
    /// The items of a bulk purchase.
    items: String,
}

impl Shown {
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

/// A script that waits for the server's word.
enum Asker {
    Owns(Thread),
    Member(Thread),
}

#[derive(Default)]
pub(super) struct ClientState {
    shown: RefCell<Option<Shown>>,
    /// Whether the host is to open the page.
    opens: Cell<bool>,
    last_call: Cell<u64>,
    asking: RefCell<HashMap<u64, Asker>>,
    /// Where the player's browser goes once they are done on the provider's page.
    back: RefCell<Option<String>>,
    /// The store of the device, if it has one.
    store: RefCell<Option<Box<dyn DeviceStore>>>,
    /// Whether the store is still to be asked for what it sold before.
    asks_store: Cell<bool>,
}

/// What a player is told where the device has no store to buy through.
const NO_STORE: &str = "Nothing can be bought on this device.";
const NOT_REACHED: &str = "The store cannot be reached now. Try again later.";
const NOT_SOLD: &str = "This item is not for sale.";
const STORE_FAILED_EACH_MONTH: &str =
    "The store could not sell this. One account of the store can have it for one player of this \
     game alone. If it did charge you, what you paid for is yours.";
const STORE_FAILED: &str =
    "The store could not sell this. If it did charge you, what you paid for is yours.";

/// Whether a prompt is for something that is paid for each month.
fn is_monthly(kind: Kind) -> bool {
    matches!(kind, Kind::Subscription | Kind::Premium)
}

/// Asks the server whether a user owns a pass.
pub(super) fn ask_owns(shared: &Shared, user: i64, pass: i64, thread: Thread) -> mlua::Result<()> {
    let (player, call) = asks(shared, Asker::Owns(thread))?;
    let texts = [call, user as u64, pass as u64].map(|n| (n as i64).to_string());
    say(shared, player, word(words::OWNS, texts, Vec::new()));
    Ok(())
}

/// Keeps who asks the server something: the player who asks, and the number of the call.
fn asks(shared: &Shared, asker: Asker) -> mlua::Result<(InstanceId, u64)> {
    let Some(player) = local_player(shared) else {
        return fail("there is no player here to ask for");
    };
    let state = &shared.market.client;
    let call = state.last_call.get() + 1;
    state.last_call.set(call);
    state.asking.borrow_mut().insert(call, asker);
    Ok((player, call))
}

/// Asks the server whether the player has the subscription that stands for Roblox Premium.
pub(super) fn ask_member(shared: &Shared, player: InstanceId, thread: Thread) -> mlua::Result<()> {
    if local_player(shared) != Some(player) {
        return fail("a client may ask this of its own player alone");
    }
    let (player, call) = asks(shared, Asker::Member(thread))?;
    say(
        shared,
        player,
        word(words::MEMBER, [call.to_string()], Vec::new()),
    );
    Ok(())
}

/// Hears the server.
pub(super) fn hear(shared: &Rc<Shared>, lua: &Lua, said: &Word) {
    let Some(player) = local_player(shared) else {
        return;
    };
    let (text, number) = (|at| said.details.text(at), |at| said.details.number(at));
    let first: u64 = text(0).parse().unwrap_or(0);
    let state = &shared.market.client;
    let mut shown = state.shown.borrow_mut();
    let ours = shown.as_mut().filter(|shown| shown.prompt.number == first);
    match said.what {
        words::SHOW => {
            let (Some(kind), Ok(id)) = (Kind::read(text(1)), text(2).parse()) else {
                return;
            };
            let (message, product) = (text(5), text(6));
            let mut store = state.store.borrow_mut();
            let now = match (message, product, store.as_mut()) {
                ("", "", _) => ShopState::Offered,
                ("", _, None) => ShopState::Told(NO_STORE.to_owned()),
                ("", _, Some(store)) => {
                    store.price(product, is_monthly(kind));
                    ShopState::Pricing
                }
                (message, ..) => ShopState::Told(message.to_owned()),
            };
            let note = text(7).to_owned();
            let (note, items) = match kind {
                Kind::Bulk => (String::new(), note),
                _ => (note, String::new()),
            };
            *shown = Some(Shown {
                prompt: ShopPrompt {
                    number: first,
                    asks: match kind {
                        Kind::Subscription | Kind::Premium => ShopKind::Subscribe,
                        Kind::Cancel => ShopKind::Cancel,
                        _ => ShopKind::Buy,
                    },
                    note,
                    can_cancel: number(1) == 1.0,
                    name: text(3).to_owned(),
                    price: text(4).to_owned(),
                    is_test: number(0) == 1.0,
                    in_store: !product.is_empty(),
                    state: now,
                },
                page: None,
                product: product.to_owned(),
                order: None,
                kind,
                id,
                tried: false,
                items,
            });
        }
        words::PAY => {
            let page = text(1);
            // The server is not trusted to open just anything on the player's machine, nor
            // anything that the player did not ask for.
            let plain = page.bytes().all(|byte| byte.is_ascii_graphic());
            let opens = plain && page.starts_with("https://");
            let asked = ours.filter(|shown| shown.prompt.state == ShopState::Asked);
            if let Some(shown) = asked.filter(|_| opens) {
                shown.prompt.state = ShopState::Paying;
                shown.page = Some(page.to_owned());
                state.opens.set(true);
            }
        }
        words::STORE => {
            // The store sells only what the player asked for, and was shown the price of.
            let asked = ours
                .filter(|shown| shown.prompt.state == ShopState::Asked && shown.product == text(2));
            let mut store = state.store.borrow_mut();
            if let (Some(shown), Some(store)) = (asked, store.as_mut()) {
                let sale = StoreSale {
                    product: text(2).to_owned(),
                    account: text(3).to_owned(),
                    order: text(1).to_owned(),
                    monthly: is_monthly(shown.kind),
                };
                shown.prompt.state = ShopState::Paying;
                shown.order = Some(sale.order.clone());
                store.buy(&sale);
            }
        }
        words::FINISH => {
            if let Some(store) = state.store.borrow_mut().as_mut() {
                store.finish(text(0), text(1));
            }
        }
        words::FAILED => {
            if let Some(shown) = ours {
                shown.prompt.state = ShopState::Told(text(1).to_owned());
            }
        }
        words::DONE => {
            let (Some(kind), Ok(id)) = (Kind::read(text(1)), text(2).parse()) else {
                return;
            };
            let bought = number(0) == 1.0;
            if let Some(shown) = ours {
                // That one is cancelled, or not yet, is told in words.
                shown.prompt.state = match bought && text(3).is_empty() {
                    true => ShopState::Bought,
                    false => ShopState::Ended(text(3).to_owned()),
                };
            }
            drop(shown);
            listing::want(shared);
            let end = End {
                kind,
                id,
                bought,
                tried: number(1) == 1.0,
                items: text(4),
            };
            finished(shared, player, end);
        }
        words::LISTED => listing::hear(shared, said),
        words::OWNED => {
            drop(shown);
            let Some(asker) = state.asking.borrow_mut().remove(&first) else {
                return;
            };
            let is = number(0) == 1.0;
            let (thread, answer) = match (asker, text(1)) {
                (Asker::Owns(thread), "") => (thread, Ok(vec![LuaValue::Boolean(is)])),
                (Asker::Member(thread), "") => {
                    let since = text(2).parse().ok().filter(|_| is);
                    let told = member_table(shared, lua, since);
                    (thread, told.map(|told| vec![told]))
                }
                (Asker::Owns(thread) | Asker::Member(thread), why) => (thread, fail(why)),
            };
            settle(shared, lua, thread, answer);
        }
        _ => {}
    }
}

/// Hears the store of the device, and tells the server what it sold.
pub(super) fn step(shared: &Shared) {
    let Some(player) = local_player(shared) else {
        return;
    };
    listing::step(shared, player);
    let state = &shared.market.client;
    let heard = {
        let mut store = state.store.borrow_mut();
        let Some(store) = store.as_mut() else {
            return;
        };
        if state.asks_store.take() {
            store.unfinished();
        }
        store.poll()
    };
    let is_shown = |shown: &Shown, order: &str| shown.order.as_deref() == Some(order);
    for said in heard {
        let mut shown = state.shown.borrow_mut();
        match said {
            StoreSaid::Price { product, price } => {
                priced(shown.as_mut(), &product, price.ok_or(NOT_SOLD));
            }
            StoreSaid::NoStore { product } => priced(shown.as_mut(), &product, Err(NO_STORE)),
            StoreSaid::NotReached { product } => {
                priced(shown.as_mut(), &product, Err(NOT_REACHED));
            }
            // Made outside the game, as with a promo code. The server could give it to nobody, so
            // it is left as it is: the store gives the money back.
            StoreSaid::Purchase { order, .. } if order.is_empty() => {
                let why = "the store of this device has a purchase that was not made in this \
                           game. It is not given, and not finished with the store";
                shared.emit(OutputLevel::Warn, why);
            }
            StoreSaid::Purchase { order, token } => {
                if let Some(shown) = shown.as_mut().filter(|shown| is_shown(shown, &order)) {
                    if shown.prompt.state == ShopState::Paying {
                        shown.prompt.state = ShopState::Asked;
                    }
                }
                let word = word(words::HANDS, [order, token], Vec::new());
                say(shared, player, word);
            }
            StoreSaid::Closed { order } => {
                let is_open = shown.as_ref().is_some_and(|shown| is_shown(shown, &order));
                drop(shown);
                say(shared, player, word(words::LEFT, [order], Vec::new()));
                if is_open {
                    close(shared);
                }
            }
            StoreSaid::Finished { order } => {
                say(shared, player, word(words::FINISHED, [order], Vec::new()));
            }
            StoreSaid::Failed { order, why } => {
                let why = format!("the store of this device could not sell: {why}");
                shared.emit(OutputLevel::Warn, &why);
                if let Some(shown) = shown.as_mut().filter(|shown| is_shown(shown, &order)) {
                    let told = match is_monthly(shown.kind) {
                        true => STORE_FAILED_EACH_MONTH,
                        false => STORE_FAILED,
                    };
                    shown.prompt.state = ShopState::Told(told.to_owned());
                }
            }
        }
    }
}

/// The store of the device has said what a product costs, or why it does not.
fn priced(shown: Option<&mut Shown>, product: &str, price: Result<String, &str>) {
    let waits =
        |shown: &&mut Shown| shown.prompt.state == ShopState::Pricing && shown.product == product;
    let Some(shown) = shown.filter(waits) else {
        return;
    };
    match price {
        Ok(price) => {
            shown.prompt.state = ShopState::Offered;
            shown.prompt.price = match is_monthly(shown.kind) {
                true => format!("{price} each month"),
                false => price,
            };
        }
        Err(why) => shown.prompt.state = ShopState::Told(why.to_owned()),
    }
}

/// Takes what is shown away, and tells the server if it is not over there.
fn close(shared: &Shared) {
    let shown = shared.market.client.shown.take();
    if let (Some(shown), Some(player)) = (shown, local_player(shared)) {
        listing::want(shared);
        if !matches!(shown.prompt.state, ShopState::Bought | ShopState::Ended(_)) {
            let texts = [shown.prompt.number.to_string()];
            say(shared, player, word(words::CLOSE, texts, Vec::new()));
            finished(shared, player, shown.end(false));
        }
    }
}

impl Runtime {
    /// Gives a client's runtime the store of its device. It is asked at once for what it sold
    /// before and the game's server has not finished.
    pub fn set_device_store(&self, store: Box<dyn DeviceStore>) {
        let state = &self.shared.market.client;
        *state.store.borrow_mut() = Some(store);
        state.asks_store.set(true);
    }

    /// What the local player is asked to buy now, for the client to show.
    pub fn shop_prompt(&self) -> Option<ShopPrompt> {
        let shown = self.shared.market.client.shown.borrow();
        shown.as_ref().map(|shown| shown.prompt.clone())
    }

    /// The local player wants what is offered.
    pub fn shop_buy(&self) {
        let mut shown = self.shared.market.client.shown.borrow_mut();
        let offered = shown
            .as_mut()
            .filter(|shown| shown.prompt.state == ShopState::Offered);
        if let (Some(shown), Some(player)) = (offered, local_player(&self.shared)) {
            shown.prompt.state = ShopState::Asked;
            shown.tried = true;
            let back = self.shared.market.client.back.borrow().clone();
            let texts = [shown.prompt.number.to_string(), back.unwrap_or_default()];
            say(&self.shared, player, word(words::BUY, texts, Vec::new()));
        }
    }

    /// The local player would cancel the subscription they are told they have: the server asks
    /// them whether they are sure.
    pub fn shop_cancel(&self) {
        let state = &self.shared.market.client;
        let can = |shown: &mut Shown| {
            let is_told = matches!(shown.prompt.state, ShopState::Told(_));
            shown.prompt.can_cancel && is_told
        };
        let shown = {
            let mut shown = state.shown.borrow_mut();
            shown.take_if(can)
        };
        if let (Some(shown), Some(player)) = (shown, local_player(&self.shared)) {
            let texts = [shown.prompt.number.to_string()];
            say(&self.shared, player, word(words::CANCEL, texts, Vec::new()));
            finished(&self.shared, player, shown.end(false));
        }
    }

    /// Where the local player's browser is to go once they are done on the page they pay on:
    /// a page of the game's, or a port of this machine that the host listens on.
    pub fn set_shop_back(&self, back: Option<String>) {
        *self.shared.market.client.back.borrow_mut() = back;
    }

    /// The local player closes what is shown. A payment that is under way may still be
    /// made, and is then given all the same.
    pub fn shop_close(&self) {
        close(&self.shared);
    }

    /// The page the local player is to pay on, once, for the host to open in a browser.
    pub fn take_shop_page(&self) -> Option<String> {
        let state = &self.shared.market.client;
        if !state.opens.take() {
            return None;
        }
        let shown = state.shown.borrow();
        shown.as_ref().and_then(|shown| shown.page.clone())
    }

    /// Has the page to pay on opened once more.
    pub fn shop_open_again(&self) {
        self.shared.market.client.opens.set(true);
    }
}
