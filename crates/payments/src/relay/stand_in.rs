//! What stands for a relay in tests of the game: it answers as `relay.mjs` does, and a test
//! plays the player who pays or does not, and whoever is between the two and lies. For what is
//! paid each month it asks the stand-in for PayPal, which has a clock of the test's.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use base64::prelude::{Engine, BASE64_URL_SAFE_NO_PAD};
use ed25519_dalek::{Signer, SigningKey};
use placewright_roles::{
    write_time, Begun, Bill, GameId, Goods, Money, OrderId, Standing, Stands, Subscription,
    SubscriptionId, Tend, Tended, Told, Went,
};
use serde_json::{json, Value};

use super::{monthly, Relay, NOTHING_THERE};
use crate::asks::{Asks, Reply, Request};
use crate::paypal::PayPal;
use crate::stand_in::{settings, StandIn as Bank};
use crate::{Provider, Teller};

const ADDRESS: &str = "https://game-ab12cd.made-up.workers.dev";

struct Kept {
    order: String,
    item: String,
    amount: String,
    state: &'static str,
}

struct State {
    key: SigningKey,
    orders: BTreeMap<String, Kept>,
    asked: usize,
    prices: BTreeMap<String, String>,
    /// How many payments it took the money of.
    taken: usize,
    /// What it answers in place of a receipt, if anything.
    receipt: Option<String>,
    down: bool,
    /// Who takes what is paid each month, and the order and the item of each subscription.
    bank: Bank,
    monthly: BTreeMap<String, (String, String)>,
    /// Whether it is from before subscriptions.
    old: bool,
    /// What it last signed for a subscription.
    last: String,
}

/// What a subscription's order is, by its name.
fn order_of(text: &str) -> Option<OrderId> {
    let mut parts = text.split('/');
    Some(OrderId {
        game: GameId(parts.next()?.parse().ok()?),
        user: parts.next()?.parse().ok()?,
        unique: parts.next()?.to_owned(),
    })
}

fn number_of(item: &str) -> Option<i64> {
    item.strip_prefix("subscription/")?.parse().ok()
}

#[derive(Clone)]
pub struct StandIn(Arc<Mutex<State>>);

impl StandIn {
    /// A relay that sells these for these dollars, each item as `product/71`.
    pub fn new(prices: &[(&str, &str)]) -> StandIn {
        let prices = prices.iter();
        StandIn(Arc::new(Mutex::new(State {
            key: SigningKey::from_bytes(&[7; 32]),
            orders: BTreeMap::new(),
            asked: 0,
            prices: prices
                .map(|(item, price)| ((*item).to_owned(), (*price).to_owned()))
                .collect(),
            taken: 0,
            receipt: None,
            down: false,
            bank: Bank::default(),
            monthly: BTreeMap::new(),
            old: false,
            last: String::new(),
        })))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// PayPal, as it is behind the relay for what is paid each month.
    pub fn bank(&self) -> Bank {
        self.state().bank.clone()
    }

    /// Whether the relay is one from before subscriptions.
    pub fn age(&self, old: bool) {
        self.state().old = old;
    }

    /// The last receipt it signed for a subscription.
    pub fn last_receipt(&self) -> String {
        self.state().last.clone()
    }

    /// What the game's pack says of it.
    pub fn relay(&self) -> Relay {
        let key = self.state().key.verifying_key();
        let key = BASE64_URL_SAFE_NO_PAD.encode(key.as_bytes());
        Relay::new(ADDRESS, &key).expect("a relay")
    }

    fn change(&self, payment: &str, state: &'static str) {
        if let Some(kept) = self.state().orders.get_mut(payment) {
            kept.state = state;
        }
    }

    /// The player agrees to pay.
    pub fn approve(&self, payment: &str) {
        self.change(payment, "approved");
    }

    /// The player's money is refused.
    pub fn decline(&self, payment: &str) {
        self.change(payment, "over");
    }

    /// Signs what a payment's receipt says as someone else would, or after `change`.
    pub fn forge(&self, payment: &str, by: [u8; 32], change: impl FnOnce(&mut Value)) -> String {
        let state = self.state();
        let mut said = said(payment, &state.orders[payment]);
        change(&mut said);
        sign(&SigningKey::from_bytes(&by), &said)
    }

    /// Answers with this in place of every receipt from now on.
    pub fn answer_receipts(&self, receipt: Option<String>) {
        self.state().receipt = receipt;
    }

    /// The true receipt of a payment.
    pub fn receipt(&self, payment: &str) -> String {
        self.forge(payment, [7; 32], |_| {})
    }

    pub fn break_down(&self, down: bool) {
        self.state().down = down;
    }

    pub fn reprice(&self, item: &str, price: &str) {
        self.state()
            .prices
            .insert(item.to_owned(), price.to_owned());
    }

    pub fn asked(&self) -> usize {
        self.state().asked
    }

    pub fn taken(&self) -> usize {
        self.state().taken
    }
}

impl State {
    fn subscribe(&mut self, wants: &Value) -> (u16, Value) {
        let text = |name: &str| wants[name].as_str().unwrap_or_default().to_owned();
        let (item, order) = (text("item"), text("order"));
        let price = self.prices.get(&item);
        let (Some(price), Some(number)) = (price, number_of(&item)) else {
            return (404, json!({ "error": "not for sale" }));
        };
        let (Some(amount), Some(id)) = (Money::parse(price, "USD"), order_of(&order)) else {
            return (400, json!({ "error": "no order" }));
        };
        let begun = self.teller().begin(&Bill {
            through: "paypal".to_owned(),
            order: id,
            goods: Goods::Subscription,
            item: number,
            name: item.clone(),
            amount,
            back: None,
        });
        match begun {
            Ok(Begun::Terms {
                address,
                payment,
                terms,
            }) => {
                self.monthly.insert(payment.clone(), (order, item));
                let plan = terms.trim_start_matches("sandbox ");
                let said = json!({
                    "payment": payment, "page": address, "plan": plan, "test": true,
                    "amount": amount.amount(), "currency": "USD",
                });
                (200, said)
            }
            Ok(_) => (502, json!({ "error": "it did not work" })),
            Err(why) => (502, json!({ "error": why })),
        }
    }

    fn teller(&self) -> Box<dyn Teller> {
        PayPal.open(&settings(), Box::new(self.bank.clone()))
    }

    fn standing(&mut self, wants: &Value, what: Tend) -> (u16, Value) {
        let text = |name: &str| wants[name].as_str().unwrap_or_default().to_owned();
        let (payment, item, order) = (text("payment"), text("item"), text("order"));
        let ours = self.monthly.get(&payment) == Some(&(order.clone(), item.clone()));
        let (Some(id), Some(number), true) = (order_of(&order), number_of(&item), ours) else {
            let why = "there is no such subscription";
            return (200, json!({ "state": "gone", "why": why }));
        };
        let now_ms = self.bank.now_ms();
        let mut record = Subscription {
            unique: id.unique.clone(),
            name: String::new(),
            through: "paypal".to_owned(),
            robux: 0,
            amount: None,
            place: 1,
            made_ms: 0,
            begun: Some(payment.clone()),
            terms: Some("sandbox ".to_owned()),
            token: None,
            standing: Standing::Agreed,
            to_cancel: false,
            is_orphan: false,
            failed: false,
            // The relay goes by the order alone, and not by the plan.
            was_paid: true,
            next_ms: None,
            lasts_ms: None,
            heard_ms: 0,
            seen_ms: 0,
            payments: Vec::new(),
        };
        let of = SubscriptionId {
            game: id.game,
            user: id.user,
            item: number,
        };
        let told = match self.teller().tend(&of, &record, what, now_ms) {
            Tended::Told(told) => told,
            Tended::Gone(why) => return (200, json!({ "state": "gone", "why": why })),
            Tended::Unknown(why) => return (502, json!({ "error": why })),
        };
        record.hear(&told, now_ms);
        let mut said = signed_of(&told, record.paid_until_ms());
        for (name, is) in [
            ("game", id.game.0.to_string()),
            ("player", id.user.to_string()),
            ("order", order),
            ("item", item),
            ("payment", payment),
            ("once", text("once")),
            ("said", write_time(now_ms)),
        ] {
            said[name] = json!(is);
        }
        let receipt = self.receipt.clone();
        let receipt = receipt.unwrap_or_else(|| sign_as(&self.key, monthly::SIGNED, &said));
        self.last.clone_from(&receipt);
        (200, json!({ "state": said["state"], "receipt": receipt }))
    }
}

/// What a receipt says of how a subscription stands.
fn signed_of(told: &Told, until_ms: Option<u64>) -> Value {
    let payments = told.payments.iter().map(|one| {
        let amount = one.amount.expect("PayPal says how much");
        json!({
            "id": one.receipt, "time": write_time(one.at_ms),
            "amount": amount.amount(), "currency": amount.currency(),
            "went": match one.went {
                Went::Paid => "paid",
                Went::Refunded => "refunded",
                Went::Failed => "failed",
            },
        })
    });
    json!({
        "plan": "P-1", "test": told.is_test, "failed": told.failed,
        "next": told.next_ms.map(write_time), "until": until_ms.map(write_time),
        "payments": payments.collect::<Vec<_>>(),
        "state": match told.stands {
            Stands::Waiting => "waiting",
            Stands::Agreed => "agreed",
            Stands::Active => "active",
            Stands::Suspended => "suspended",
            Stands::Cancelled => "cancelled",
            Stands::Over => "over",
        },
    })
}

fn said(payment: &str, kept: &Kept) -> Value {
    let mut parts = kept.order.split('/');
    json!({
        "game": parts.next(), "player": parts.next(), "order": kept.order, "item": kept.item,
        "payment": payment, "taken": format!("TAKEN-{payment}"),
        "amount": kept.amount, "currency": "USD",
    })
}

fn sign(key: &SigningKey, said: &Value) -> String {
    sign_as(key, "placewright-receipt-1.", said)
}

fn sign_as(key: &SigningKey, before: &str, said: &Value) -> String {
    let body = BASE64_URL_SAFE_NO_PAD.encode(said.to_string());
    let signature = key.sign(format!("{before}{body}").as_bytes());
    let signature = BASE64_URL_SAFE_NO_PAD.encode(signature.to_bytes());
    format!("{body}.{signature}")
}

impl Asks for StandIn {
    fn ask(&self, request: &Request) -> Result<Reply, String> {
        let mut state = self.state();
        state.asked += 1;
        if state.down {
            return Err("the connection was closed".to_owned());
        }
        let reply = |status, body: Value| {
            let body = body.to_string();
            Ok(Reply { status, body })
        };
        let wants: Value = serde_json::from_str(&request.body).unwrap_or_default();
        let text = |name: &str| wants[name].as_str().unwrap_or_default().to_owned();
        let path = request.address.strip_prefix(ADDRESS);
        let standing = match path {
            Some("/subscriptions") if !state.old => {
                let (status, said) = state.subscribe(&wants);
                return reply(status, said);
            }
            Some("/subscriptions/look") => Some(Tend::Look),
            Some("/subscriptions/activate") => Some(Tend::Begin),
            Some("/subscriptions/cancel") => Some(Tend::Cancel),
            _ => None,
        };
        if let Some(what) = standing.filter(|_| !state.old) {
            let (status, said) = state.standing(&wants, what);
            return reply(status, said);
        }
        match path {
            Some("/orders") => {
                let Some(amount) = state.prices.get(&text("item")).cloned() else {
                    return reply(404, json!({ "error": "not for sale" }));
                };
                let payment = format!("PAY{}", state.orders.len() + 1);
                let page = format!("https://www.sandbox.paypal.com/checkoutnow?token={payment}");
                let answer = json!({
                    "payment": payment, "page": page, "amount": amount, "currency": "USD",
                });
                let kept = Kept {
                    order: text("order"),
                    item: text("item"),
                    amount,
                    state: "waiting",
                };
                state.orders.insert(payment, kept);
                reply(200, answer)
            }
            Some("/look") => {
                let payment = text("payment");
                let State {
                    key,
                    orders,
                    taken,
                    receipt,
                    ..
                } = &mut *state;
                let ours =
                    |kept: &&mut Kept| kept.order == text("order") && kept.item == text("item");
                let Some(kept) = orders.get_mut(&payment).filter(ours) else {
                    return reply(
                        200,
                        json!({ "state": "over", "why": "there is no such order" }),
                    );
                };
                if kept.state == "approved" {
                    kept.state = "paid";
                    *taken += 1;
                }
                let mut answer = json!({ "state": kept.state });
                match kept.state {
                    "paid" => {
                        let own = || sign(key, &said(&payment, kept));
                        answer["receipt"] = json!(receipt.clone().unwrap_or_else(own));
                    }
                    "over" => answer["why"] = json!("PayPal says the capture is DECLINED"),
                    _ => {}
                }
                reply(200, answer)
            }
            _ => reply(404, json!({ "error": NOTHING_THERE })),
        }
    }
}
