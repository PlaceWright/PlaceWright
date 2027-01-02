//! PayPal, with the client id and the secret of an app of the developer's: its Orders API,
//! version 2, for what is bought once, and [`subscriptions`] for what is paid each month.
//!
//! An order is made for the price, and the player agrees to pay it on PayPal's page. PayPal
//! is then asked how the order stands, and once the player has agreed the money is taken
//! with a capture. PayPal calls nobody. All of it is as PayPal's public documentation says.

mod closing;
mod subscriptions;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use base64::prelude::{Engine, BASE64_STANDARD};
use placewright_roles::{
    Begun, Bill, Goods, Looked, Money, Order, OrderId, Platform, Subscription, SubscriptionId,
    Tend, Tended,
};
use serde_json::{json, Value};

use crate::asks::{is_plain, Asks, Method, Reply, Request};
use crate::provider::Closer;
use crate::{Fault, Field, Provider, Settings, Step, Teller, Use, PAGES};

/// PayPal's own servers, and those that move no real money.
const LIVE: &str = "https://api-m.paypal.com";
const SANDBOX: &str = "https://api-m.sandbox.paypal.com";

/// The most characters of what is bought that PayPal shows.
const MOST_NAME: usize = 127;

const CLIENT_ID: &str = "client-id";
const SECRET: &str = "secret";
const MODE: &str = "mode";

pub(crate) struct PayPal;

fn check_word(text: &str) -> Result<(), String> {
    match text.len() <= 300 && text.bytes().all(|byte| byte.is_ascii_graphic()) {
        true => Ok(()),
        false => Err("must be one word, as PayPal shows it".to_owned()),
    }
}

impl Provider for PayPal {
    fn name(&self) -> &'static str {
        "paypal"
    }

    fn title(&self) -> &'static str {
        "PayPal"
    }

    fn fields(&self) -> &'static [Field] {
        const BOTH: &[Use] = &[Use::Hosted, Use::Alone];
        &[
            Field {
                key: MODE,
                label: "PayPal mode",
                hint: "live",
                help: "Live takes real money, and needs a PayPal business account that PayPal has \
                       verified. Sandbox is PayPal's own place to try things in: no money moves, \
                       and it has a client id and a secret of its own. To try buying, choose \
                       Sandbox first and come back for Live.",
                choices: &[("live", "Live"), ("sandbox", "Sandbox")],
                needed: BOTH,
                secret: false,
                check: |text| match text {
                    "live" | "sandbox" => Ok(()),
                    _ => Err("must be live or sandbox".to_owned()),
                },
            },
            Field {
                key: CLIENT_ID,
                label: "PayPal client id",
                hint: "AbCd1234",
                help: "The client id of your app: at developer.paypal.com, under Apps & \
                       Credentials, make an app for the mode chosen and copy its client ID.",
                choices: &[],
                needed: BOTH,
                secret: false,
                check: check_word,
            },
            Field {
                key: SECRET,
                label: "PayPal secret",
                hint: "EfGh5678",
                help: "The secret PayPal shows beside the client id. Whoever has it can act as \
                       you, so only your servers and your relay are given it: no player's \
                       files hold it, and nor does the project file.",
                choices: &[],
                needed: BOTH,
                secret: true,
                check: check_word,
            },
        ]
    }

    fn platforms(&self) -> &'static [Platform] {
        PAGES
    }

    fn guide(&self) -> &'static [Step] {
        const STEPS: &[Step] = &[
            Step::on(
                "Log in to PayPal's developer dashboard, or sign up there, and open `Apps & \
                 Credentials` for the sandbox.",
                "Open your sandbox apps",
                "https://developer.paypal.com/dashboard/applications/sandbox",
            )
            .when(MODE, "sandbox"),
            Step::on(
                "Log in to PayPal's developer dashboard with your business account, open `Apps & \
                 Credentials` and turn it to `Live`.",
                "Open PayPal's dashboard",
                "https://developer.paypal.com/dashboard/",
            )
            .when(MODE, "live"),
            Step::plain(
                "Click `Create App` and name it after your game, or open the `Default \
                 Application` that is there.",
            ),
            Step::plain("Copy its client ID and its client secret into the boxes below."),
        ];
        STEPS
    }

    fn check(&self, settings: &Settings, asks: &dyn Asks) -> Result<String, Fault> {
        AtWork::new(settings, asks).token()?;
        Ok(match settings.get(MODE).map(String::as_str) {
            Some("sandbox") => "PayPal knows your sandbox app. Pay as the personal account under Testing Tools, Sandbox \
                 Accounts, on its dashboard.",
            _ => "PayPal knows your app. Players pay real money.",
        }
        .to_owned())
    }

    fn relay(&self) -> Option<&'static str> {
        Some(include_str!("../../relay/paypal.mjs"))
    }

    fn serves(&self, _: Use) -> Result<(), &'static str> {
        Ok(())
    }

    fn subscribes(&self, _: Use) -> bool {
        true
    }

    fn cancelled_at(&self) -> Option<&'static str> {
        // <https://www.paypal.com/us/cshelp/article/what-is-an-automatic-payment-and-how-do-i-update-or-cancel-one-help240>
        Some("at paypal.com, under Settings, Payments, Automatic payments")
    }

    fn takes(&self, currency: &str) -> bool {
        // Those of the engine's list are PayPal's; the yuan only between accounts in China.
        Money::currencies().any(|known| known == currency) && currency != "CNY"
    }

    fn open(&self, settings: &Settings, asks: Box<dyn Asks>) -> Box<dyn Teller> {
        Box::new(AtWork::new(settings, asks))
    }

    fn closer(&self, settings: &Settings, asks: Box<dyn Asks>) -> Option<Box<dyn Closer>> {
        Some(Box::new(AtWork::new(settings, asks)))
    }
}

struct AtWork<A> {
    host: &'static str,
    basic: String,
    asks: A,
    /// What the calls are made with, and until when it is good.
    token: Option<(String, Instant)>,
    /// The plans that were found or made, by the game, the subscription and the price.
    plans: HashMap<(u64, i64, String), String>,
}

/// Where the calls of the Orders API go.
const ORDERS: &str = "/v2/checkout/orders";

/// What a part of an answer says, or nothing.
fn text<'a>(value: &'a Value, at: &str) -> &'a str {
    value.pointer(at).and_then(Value::as_str).unwrap_or("")
}

/// What is wrong, in PayPal's own names for it.
fn wrong(reply: &Reply) -> String {
    let said: Value = serde_json::from_str(&reply.body).unwrap_or_default();
    let names = ["/details/0/issue", "/name", "/error"].map(|at| text(&said, at));
    let name = names.into_iter().find(|name| !name.is_empty());
    let id = text(&said, "/debug_id");
    let id = if id.is_empty() {
        String::new()
    } else {
        format!(", debug id {id}")
    };
    format!(
        "PayPal answered {} {}{id}",
        reply.status,
        name.unwrap_or("")
    )
}

fn is_good(reply: &Reply) -> bool {
    matches!(reply.status, 200 | 201 | 204)
}

impl<A: Asks> AtWork<A> {
    fn new(settings: &Settings, asks: A) -> AtWork<A> {
        let of = |key: &str| settings.get(key).cloned().unwrap_or_default();
        let pair = format!("{}:{}", of(CLIENT_ID), of(SECRET));
        AtWork {
            host: match of(MODE).as_str() {
                "sandbox" => SANDBOX,
                _ => LIVE,
            },
            basic: format!("Basic {}", BASE64_STANDARD.encode(pair)),
            asks,
            token: None,
            plans: HashMap::new(),
        }
    }

    fn token(&mut self) -> Result<String, Fault> {
        if let Some((token, until)) = &self.token {
            if *until > Instant::now() {
                return Ok(token.clone());
            }
        }
        let asked = self.asks.ask(&Request {
            method: Method::Post,
            address: format!("{}/v1/oauth2/token", self.host),
            headers: vec![
                ("Authorization", self.basic.clone()),
                (
                    "Content-Type",
                    "application/x-www-form-urlencoded".to_owned(),
                ),
            ],
            body: "grant_type=client_credentials".to_owned(),
        });
        let reply = asked.map_err(|why| Fault::not_reached("PayPal", &why))?;
        if reply.status == 401 {
            let mode = if self.host == SANDBOX {
                "Sandbox"
            } else {
                "Live"
            };
            return Err(Fault::new(
                "Client id or secret refused",
                format!(
                    "PayPal does not know this client id with this secret in {mode}. Copy both \
                     again from one app, under {mode} on PayPal's dashboard."
                ),
            ));
        }
        let answered = format!("PayPal answered {}", reply.status);
        if !is_good(&reply) {
            return Err(Fault::passing(
                answered,
                format!("{}. Try again later.", wrong(&reply)),
            ));
        }
        let said: Value = serde_json::from_str(&reply.body).unwrap_or_default();
        let token = text(&said, "/access_token").to_owned();
        if token.is_empty() || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(Fault::passing(
                answered,
                "PayPal gave no access token. Try again later.",
            ));
        }
        let seconds = said["expires_in"].as_u64().unwrap_or(0);
        let until = Instant::now() + Duration::from_secs(seconds.saturating_sub(60).min(86_400));
        self.token = Some((token.clone(), until));
        Ok(token)
    }

    /// Makes a call. `once` names it, so that made again it is not done again.
    fn call(&mut self, path: &str, post: Option<(&Value, String)>) -> Result<Reply, String> {
        let mut retried = false;
        loop {
            let token = self.token().map_err(|fault| fault.why)?;
            let mut headers = vec![
                ("Authorization", format!("Bearer {token}")),
                ("Content-Type", "application/json".to_owned()),
                ("Prefer", "return=representation".to_owned()),
            ];
            let (method, body) = match &post {
                None => (Method::Get, String::new()),
                Some((body, once)) => {
                    headers.push(("PayPal-Request-Id", once.clone()));
                    (Method::Post, body.to_string())
                }
            };
            let reply = self.asks.ask(&Request {
                method,
                address: format!("{}{path}", self.host),
                headers,
                body,
            })?;
            // A token PayPal no longer takes is asked for anew, once.
            if reply.status == 401 && !retried {
                retried = true;
                self.token = None;
                continue;
            }
            return Ok(reply);
        }
    }

    /// Takes the money of an order the player has agreed to.
    fn capture(&mut self, order: &OrderId, payment: &str) -> Looked {
        // At most 38 characters, and another than the order was made with.
        let once = format!("take-{}", order.unique);
        match self.call(
            &format!("{ORDERS}/{payment}/capture"),
            Some((&json!({}), once)),
        ) {
            Ok(reply) if is_good(&reply) => {
                let said: Value = serde_json::from_str(&reply.body).unwrap_or_default();
                taken(&said)
            }
            Ok(reply) if reply.status == 422 && !reply.body.contains("ORDER_ALREADY_CAPTURED") => {
                Looked::Over(wrong(&reply))
            }
            // Taken already, being taken, or PayPal is out of breath: it is looked at again.
            Ok(reply) => Looked::Unknown(wrong(&reply)),
            Err(why) => Looked::Unknown(why),
        }
    }
}

/// What came of taking the money: a completed order may well have been declined.
fn taken(order: &Value) -> Looked {
    let capture = &order["purchase_units"][0]["payments"]["captures"][0];
    let status = text(capture, "/status");
    let amount = &capture["amount"];
    let amount = Money::parse(text(amount, "/value"), text(amount, "/currency_code"));
    match (status, amount) {
        ("COMPLETED", Some(amount)) => Looked::Paid {
            amount: Some(amount),
            receipt: text(capture, "/id").to_owned(),
            is_test: false,
        },
        ("PENDING", _) => Looked::Coming,
        ("DECLINED" | "FAILED" | "REFUNDED" | "PARTIALLY_REFUNDED", _) => {
            Looked::Over(format!("PayPal says the capture is {status}"))
        }
        _ => Looked::Unknown("PayPal says nothing of what it took".to_owned()),
    }
}

impl<A: Asks> Teller for AtWork<A> {
    fn tend(
        &mut self,
        id: &SubscriptionId,
        record: &Subscription,
        what: Tend,
        now_ms: u64,
    ) -> Tended {
        let tended = self.tended(id, record, what, now_ms);
        tended.unwrap_or_else(Tended::Unknown)
    }

    fn begin(&mut self, bill: &Bill) -> Result<Begun, String> {
        if bill.goods == Goods::Subscription {
            return self.subscribe(bill);
        }
        let name: String = bill.name.chars().take(MOST_NAME).collect();
        let mut page = json!({
            "user_action": "PAY_NOW",
            // Nothing is sent by post.
            "shipping_preference": "NO_SHIPPING",
            "payment_method_preference": "IMMEDIATE_PAYMENT_REQUIRED",
        });
        if let Some(back) = &bill.back {
            page["return_url"] = json!(back);
            page["cancel_url"] = json!(back);
        }
        let mut unit = json!({
            "custom_id": bill.order.to_string(),
            "amount": { "currency_code": bill.amount.currency(), "value": bill.amount.amount() },
        });
        if !name.is_empty() {
            unit["description"] = json!(name);
        }
        let order = json!({
            "intent": "CAPTURE",
            "purchase_units": [unit],
            "payment_source": { "paypal": { "experience_context": page } },
        });
        let reply = self.call(ORDERS, Some((&order, bill.order.unique.clone())))?;
        if !is_good(&reply) {
            return Err(wrong(&reply));
        }
        let said: Value = serde_json::from_str(&reply.body).unwrap_or_default();
        let links = said["links"].as_array().map(Vec::as_slice);
        let link = links.unwrap_or_default().iter().find(|link| {
            // The second is of an order made without saying how it is paid.
            matches!(text(link, "/rel"), "payer-action" | "approve")
        });
        let address = link.map_or("", |link| text(link, "/href")).to_owned();
        let payment = text(&said, "/id").to_owned();
        if !is_plain(&payment) || !address.starts_with("https://") {
            return Err("PayPal gave no page to pay on".to_owned());
        }
        Ok(Begun::Page { address, payment })
    }

    fn look(&mut self, order: &OrderId, begun: &Order) -> Looked {
        let payment = begun.begun.as_deref().unwrap_or_default();
        if !is_plain(payment) {
            return Looked::Over("PayPal names no order so".to_owned());
        }
        let reply = match self.call(&format!("{ORDERS}/{payment}"), None) {
            Ok(reply) => reply,
            Err(why) => return Looked::Unknown(why),
        };
        if reply.status == 404 {
            // One nobody agreed to in time is forgotten.
            return Looked::Over(wrong(&reply));
        }
        if !is_good(&reply) {
            return Looked::Unknown(wrong(&reply));
        }
        let said: Value = serde_json::from_str(&reply.body).unwrap_or_default();
        if text(&said["purchase_units"][0], "/custom_id") != order.to_string() {
            return Looked::Over("PayPal's order is of something else".to_owned());
        }
        match text(&said, "/status") {
            "CREATED" | "SAVED" | "PAYER_ACTION_REQUIRED" => Looked::Waiting,
            "APPROVED" => self.capture(order, payment),
            "COMPLETED" => taken(&said),
            "VOIDED" => Looked::Over("PayPal says the order is void".to_owned()),
            other => Looked::Unknown(format!("PayPal says the order is `{other}`")),
        }
    }
}

#[cfg(test)]
mod tests {
    use placewright_roles::{GameId, Goods};

    use super::*;
    use crate::stand_in::{settings, StandIn};

    fn bill(unique: &str) -> Bill {
        Bill {
            through: "paypal".to_owned(),
            order: OrderId {
                game: GameId(9),
                user: 42,
                unique: unique.to_owned(),
            },
            goods: Goods::Product,
            item: 71,
            name: "100 coins & a hat".to_owned(),
            amount: Money::new(300, "USD").unwrap(),
            back: Some("http://127.0.0.1:5/signed-in".to_owned()),
        }
    }

    fn begun(teller: &mut dyn Teller, bill: &Bill) -> String {
        match teller.begin(bill) {
            Ok(Begun::Page { payment, address }) => {
                assert!(address.starts_with("https://"), "{address}");
                payment
            }
            other => panic!("{other:?}"),
        }
    }

    /// Asks after an order whose payment has this name.
    fn look(teller: &mut dyn Teller, id: &OrderId, payment: &str) -> Looked {
        let order = Order {
            goods: Goods::Product,
            item: 71,
            robux: 300,
            through: "paypal".to_owned(),
            amount: Money::new(300, "USD"),
            place: 1,
            made_ms: 5,
            begun: Some(payment.to_owned()),
            token: None,
            paid: None,
        };
        teller.look(id, &order)
    }

    fn paid() -> Looked {
        Looked::Paid {
            amount: Money::new(300, "USD"),
            receipt: "TAKEN-1".to_owned(),
            is_test: false,
        }
    }

    #[test]
    fn an_order_is_made_as_paypal_documents_it() {
        let paypal = StandIn::default();
        let mut teller = PayPal.open(&settings(), Box::new(paypal.clone()));
        begun(&mut *teller, &bill("ab"));
        let asked = paypal.asked();
        assert_eq!(asked[0].address, format!("{SANDBOX}/v1/oauth2/token"));
        assert_eq!(asked[0].body, "grant_type=client_credentials");
        let header = |at: usize, name: &str| {
            let headers = &asked[at].headers;
            let found = headers.iter().find(|(known, _)| *known == name);
            found.map(|(_, value)| value.as_str())
        };
        assert_eq!(
            header(0, "Authorization"),
            Some("Basic b3VyLWFwcDpvdXItc2VjcmV0")
        );
        assert_eq!(asked[1].address, format!("{SANDBOX}/v2/checkout/orders"));
        assert_eq!(header(1, "Authorization"), Some("Bearer token-1"));
        assert_eq!(header(1, "PayPal-Request-Id"), Some("ab"));
        let order: Value = serde_json::from_str(&asked[1].body).unwrap();
        let unit = &order["purchase_units"][0];
        assert_eq!(order["intent"], "CAPTURE");
        assert_eq!(
            unit["amount"],
            json!({ "currency_code": "USD", "value": "3.00" })
        );
        assert_eq!(unit["custom_id"], "9/42/ab");
        assert_eq!(unit["description"], "100 coins & a hat");
        let page = &order["payment_source"]["paypal"]["experience_context"];
        assert_eq!(page["return_url"], "http://127.0.0.1:5/signed-in");
        assert_eq!(page["user_action"], "PAY_NOW");
    }

    #[test]
    fn money_is_taken_once_and_only_when_the_player_has_agreed() {
        let paypal = StandIn::default();
        let mut teller = PayPal.open(&settings(), Box::new(paypal.clone()));
        let bill = bill("ab");
        let id = begun(&mut *teller, &bill);
        assert_eq!(
            begun(&mut *teller, &bill),
            id,
            "made again, it is one order"
        );
        assert_eq!(look(&mut *teller, &bill.order, &id), Looked::Waiting);
        assert_eq!(paypal.captures(), 0);
        paypal.approve(&id);
        // The answer is lost on the way, after the money was taken.
        paypal.lose_next_capture();
        assert!(matches!(
            look(&mut *teller, &bill.order, &id),
            Looked::Unknown(_)
        ));
        assert_eq!(look(&mut *teller, &bill.order, &id), paid());
        // And another server asks again.
        let mut other = PayPal.open(&settings(), Box::new(paypal.clone()));
        assert_eq!(look(&mut *other, &bill.order, &id), paid());
        assert_eq!(paypal.captures(), 1);
        // One token did for each.
        let tokens = paypal.asked();
        let tokens = tokens.iter().filter(|one| one.address.ends_with("/token"));
        assert_eq!(tokens.count(), 2);
        // Someone else's order is not taken for this one.
        let mut theirs = bill.order.clone();
        theirs.user = 43;
        assert!(matches!(look(&mut *teller, &theirs, &id), Looked::Over(_)));
    }

    #[test]
    fn what_is_declined_lapsed_or_on_its_way_is_told_apart() {
        let paypal = StandIn::default();
        let mut teller = PayPal.open(&settings(), Box::new(paypal.clone()));
        let mut agreed = |unique: &str, capture: &str| {
            let bill = bill(unique);
            let id = begun(&mut *teller, &bill);
            paypal.approve(&id);
            paypal.answer_captures(capture);
            let first = look(&mut *teller, &bill.order, &id);
            (first, look(&mut *teller, &bill.order, &id))
        };
        assert!(matches!(
            agreed("a", "INSTRUMENT_DECLINED").0,
            Looked::Over(_)
        ));
        assert!(matches!(
            agreed("b", "DECLINED"),
            (Looked::Over(_), Looked::Over(_))
        ));
        assert_eq!(agreed("c", "PENDING"), (Looked::Coming, Looked::Coming));
        let lapsed = bill("d");
        let id = begun(&mut *teller, &lapsed);
        paypal.forget(&id);
        assert!(matches!(
            look(&mut *teller, &lapsed.order, &id),
            Looked::Over(_)
        ));
    }

    #[test]
    fn a_token_that_ran_out_is_asked_for_anew_and_trouble_is_no_answer() {
        let paypal = StandIn::default();
        let mut teller = PayPal.open(&settings(), Box::new(paypal.clone()));
        let bill = bill("ab");
        let id = begun(&mut *teller, &bill);
        paypal.end_tokens();
        assert_eq!(look(&mut *teller, &bill.order, &id), Looked::Waiting);
        paypal.break_down(true);
        assert!(matches!(
            look(&mut *teller, &bill.order, &id),
            Looked::Unknown(_)
        ));
        paypal.break_down(false);
        assert_eq!(look(&mut *teller, &bill.order, &id), Looked::Waiting);
        let mut wrong = settings();
        wrong.insert(SECRET.to_owned(), "not-it".to_owned());
        let mut teller = PayPal.open(&wrong, Box::new(paypal));
        let why = teller.begin(&bill).unwrap_err();
        assert!(why.contains("does not know this client id"), "{why}");
        assert!(!why.contains("not-it"));
    }
}
