//! The relay: a small program on a host of the developer's choice that takes the payments of
//! a game played on the player's own machine, and holds the provider's secret, which that
//! machine may not.
//!
//! - [`Relay`] is what the game knows of it: where it is, and the key its receipts are
//!   signed with. [`Alone`] puts it to work, behind the same [`Cashier`] a hosted game's
//!   provider is.
//! - [`Package`] is the relay as it is deployed: its code, what it sells and its secrets.
//!
//! Its own code is in `crates/payments/relay`, and its protocol in
//! `.claude/docs/design/purchase-relay.md`.

mod monthly;
mod package;
mod receipt;
pub mod stand_in;

use ed25519_dalek::VerifyingKey;
use placewright_roles::{
    Begun, Bill, Goods, Looked, Money, Order, OrderId, Subscription, SubscriptionId, Tend, Tended,
    RELAY,
};
use serde_json::{json, Value};

use crate::asks::{is_plain, Asks, Method, Request};
use crate::till::Counter;
use crate::{Alone, Cashier, Teller, PAGES};

pub use package::{relay_name, try_out, Package, PRIVATE_KEY};
pub use receipt::make_key;

/// What a relay says of a route it does not have.
const NOTHING_THERE: &str = "nothing is here";

/// What an item is called between the game and its relay: `product/71`.
fn item_name(goods: Goods, id: impl std::fmt::Display) -> String {
    format!("{}/{id}", goods.name())
}

/// Where a game's relay is, and what its receipts are signed with. Neither is a secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relay {
    address: String,
    key: String,
}

impl Relay {
    /// A relay by its address, over HTTPS alone, and the public half of its key.
    pub fn new(address: &str, key: &str) -> Result<Relay, String> {
        let host = address.strip_prefix("https://").unwrap_or_default();
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || b".-:".contains(&byte);
        if host.is_empty() || !host.bytes().all(plain) {
            return Err("the relay's address must be https:// and a host's name alone".to_owned());
        }
        if receipt::read_key(key).is_none() {
            return Err("the relay's key is damaged".to_owned());
        }
        Ok(Relay {
            address: address.to_owned(),
            key: key.to_owned(),
        })
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    /// Goes to work, with no other way to pay beside it.
    pub fn open(&self, asks: Box<dyn Asks>) -> Result<Cashier, String> {
        let alone = Alone {
            relay: Some(self.clone()),
            stores: Vec::new(),
        };
        alone.open(asks)
    }

    pub(crate) fn counter(&self, asks: Box<dyn Asks>) -> Result<Counter, String> {
        let key = receipt::read_key(&self.key).ok_or("the relay's key is damaged")?;
        let teller = AtWork {
            address: self.address.clone(),
            key,
            asks,
        };
        // Whoever takes the money behind it, the player pays on a page.
        Ok(Counter {
            name: RELAY,
            believes: Box::new(move |id, record| monthly::believed(&key, id, record)),
            platforms: PAGES,
            product: Box::new(|_, _| None),
            subscribes: true,
            teller: Box::new(teller),
        })
    }
}

struct AtWork {
    address: String,
    key: VerifyingKey,
    asks: Box<dyn Asks>,
}

/// What an answer of the relay's says is wrong.
fn wrong(status: u16, said: &Value) -> String {
    let why = said["error"].as_str().unwrap_or("nothing more");
    format!("the relay answered {status}: {why}")
}

impl AtWork {
    /// What a call is answered with, its status first.
    fn ask(&self, path: &str, body: &Value) -> Result<(u16, Value), String> {
        let reply = self.asks.ask(&Request {
            method: Method::Post,
            address: format!("{}{path}", self.address),
            headers: vec![("Content-Type", "application/json".to_owned())],
            body: body.to_string(),
        })?;
        let said = serde_json::from_str(&reply.body).unwrap_or_default();
        Ok((reply.status, said))
    }

    fn good(&self, status: u16, said: Value) -> Result<Value, String> {
        match (status, said.is_object()) {
            (200, true) => Ok(said),
            (200, false) => Err("the relay's answer is garbled".to_owned()),
            _ => Err(wrong(status, &said)),
        }
    }

    fn call(&self, path: &str, body: &Value) -> Result<Value, String> {
        let (status, said) = self.ask(path, body)?;
        self.good(status, said)
    }

    /// What the relay is asked to begin.
    fn wants(&self, bill: &Bill) -> Value {
        let mut wants = json!({
            "order": bill.order.to_string(),
            "item": item_name(bill.goods, bill.item),
        });
        if let Some(back) = &bill.back {
            wants["back"] = json!(back);
        }
        wants
    }

    /// The relay says what it asks for. A player who was shown another price is not sent to pay
    /// it.
    fn same_price(&self, said: &Value, bill: &Bill) -> Result<(), String> {
        let text = |name: &str| said[name].as_str().unwrap_or_default();
        if Money::parse(text("amount"), text("currency")) == Some(bill.amount) {
            return Ok(());
        }
        Err(format!(
            "the relay sells it for {} {} and this copy of the game for {} {}: one of them is \
             older than the other",
            text("amount"),
            text("currency"),
            bill.amount.amount(),
            bill.amount.currency()
        ))
    }
}

impl Teller for AtWork {
    fn begin(&mut self, bill: &Bill) -> Result<Begun, String> {
        if bill.goods == Goods::Subscription {
            return self.subscribe(bill);
        }
        let said = self.call("/orders", &self.wants(bill))?;
        self.same_price(&said, bill)?;
        let text = |name: &str| said[name].as_str().unwrap_or_default();
        let (payment, page) = (text("payment"), text("page"));
        if !is_plain(payment) || !page.starts_with("https://") {
            return Err("the relay gave no page to pay on".to_owned());
        }
        Ok(Begun::Page {
            address: page.to_owned(),
            payment: payment.to_owned(),
        })
    }

    fn look(&mut self, id: &OrderId, order: &Order) -> Looked {
        let wants = json!({
            "order": id.to_string(),
            "item": item_name(order.goods, order.item),
            "payment": order.begun,
        });
        let said = match self.call("/look", &wants) {
            Ok(said) => said,
            Err(why) => return Looked::Unknown(why),
        };
        let text = |name: &str| said[name].as_str().unwrap_or_default();
        match text("state") {
            "waiting" => Looked::Waiting,
            "coming" => Looked::Coming,
            "over" => Looked::Over(text("why").to_owned()),
            // Only the receipt is believed. A bad one ends nothing: the player may have paid.
            "paid" => match receipt::paid(&self.key, text("receipt"), id, order) {
                Some(amount) => Looked::Paid {
                    amount: Some(amount),
                    receipt: text("receipt").to_owned(),
                    is_test: false,
                },
                None => Looked::Unknown("the receipt is not the relay's for this order".into()),
            },
            _ => Looked::Unknown("the relay's answer says nothing".to_owned()),
        }
    }

    fn tend(
        &mut self,
        id: &SubscriptionId,
        record: &Subscription,
        what: Tend,
        _now_ms: u64,
    ) -> Tended {
        self.tended(id, record, what)
            .unwrap_or_else(Tended::Unknown)
    }
}
