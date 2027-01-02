//! What stands for PayPal's servers in tests: it answers the calls of the Orders API as
//! PayPal's public documentation says they are answered, and a test plays the player who
//! agrees or does not. Clones share their orders, as servers that ask one PayPal do.

mod subscriptions;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{json, Value};

use crate::asks::{Asks, Method, Reply, Request};
use crate::Settings;

/// The one developer it knows.
pub fn settings() -> Settings {
    let pairs = [
        ("client-id", "our-app"),
        ("secret", "our-secret"),
        ("mode", "sandbox"),
    ];
    let pairs = pairs.map(|(key, value)| (key.to_owned(), value.to_owned()));
    Settings::from(pairs)
}

struct Kept {
    request_id: String,
    unit: Value,
    status: &'static str,
    capture: Option<Value>,
}

#[derive(Default)]
struct State {
    orders: BTreeMap<String, Kept>,
    asked: Vec<Request>,
    tokens: usize,
    /// The number of the oldest token still taken.
    oldest: usize,
    captures: usize,
    capture_says: String,
    loses: bool,
    broken: bool,
    shelf: subscriptions::Shelf,
}

#[derive(Clone, Default)]
pub struct StandIn(Arc<Mutex<State>>);

fn reply(status: u16, body: &Value) -> Result<Reply, String> {
    let body = body.to_string();
    Ok(Reply { status, body })
}

fn error(status: u16, name: &str, issue: &str) -> Result<Reply, String> {
    let details = json!([{ "issue": issue }]);
    reply(
        status,
        &json!({ "name": name, "details": details, "debug_id": "b1d1" }),
    )
}

fn shown(id: &str, kept: &Kept) -> Value {
    let mut unit = kept.unit.clone();
    if let Some(capture) = &kept.capture {
        unit["payments"] = json!({ "captures": [capture] });
    }
    let page = format!("https://www.sandbox.paypal.com/checkoutnow?token={id}");
    json!({
        "id": id,
        "status": kept.status,
        "purchase_units": [unit],
        "links": [
            { "rel": "self", "href": format!("https://api-m.paypal.com/v2/checkout/orders/{id}") },
            { "rel": "payer-action", "href": page },
        ],
    })
}

impl StandIn {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, id: &str, change: impl FnOnce(&mut Kept)) {
        if let Some(kept) = self.state().orders.get_mut(id) {
            change(kept);
        }
    }

    /// The player agrees to pay, on PayPal's page.
    pub fn approve(&self, id: &str) {
        self.change(id, |kept| kept.status = "APPROVED");
    }

    /// The order is too old: PayPal knows it no longer.
    pub fn forget(&self, id: &str) {
        self.state().orders.remove(id);
    }

    /// How captures end from now on: `COMPLETED`, another status of a capture, or an issue
    /// it is refused for.
    pub fn answer_captures(&self, says: &str) {
        self.state().capture_says = says.to_owned();
    }

    /// The next capture is made, and its answer never comes.
    pub fn lose_next_capture(&self) {
        self.state().loses = true;
    }

    /// No token given so far is taken any more.
    pub fn end_tokens(&self) {
        let mut state = self.state();
        state.oldest = state.tokens + 1;
    }

    pub fn break_down(&self, broken: bool) {
        self.state().broken = broken;
    }

    /// How often money was taken.
    pub fn captures(&self) -> usize {
        self.state().captures
    }

    /// Every request so far.
    pub fn asked(&self) -> Vec<Request> {
        self.state().asked.clone()
    }

    fn capture(state: &mut State, id: &str) -> Result<Reply, String> {
        let says = match state.capture_says.as_str() {
            "" => "COMPLETED".to_owned(),
            says => says.to_owned(),
        };
        let taken = state.captures + 1;
        let Some(kept) = state.orders.get_mut(id) else {
            return error(404, "RESOURCE_NOT_FOUND", "INVALID_RESOURCE_ID");
        };
        if kept.capture.is_none() {
            if kept.status != "APPROVED" {
                return error(422, "UNPROCESSABLE_ENTITY", "ORDER_NOT_APPROVED");
            }
            if says == "INSTRUMENT_DECLINED" {
                kept.status = "PAYER_ACTION_REQUIRED";
                return error(422, "UNPROCESSABLE_ENTITY", &says);
            }
            kept.status = "COMPLETED";
            kept.capture = Some(json!({
                "id": format!("TAKEN-{taken}"),
                "status": says,
                "amount": kept.unit["amount"],
            }));
            state.captures = taken;
        }
        let answer = shown(id, &state.orders[id]);
        if std::mem::take(&mut state.loses) {
            return Err("the connection was closed".to_owned());
        }
        reply(201, &answer)
    }
}

impl Asks for StandIn {
    fn ask(&self, request: &Request) -> Result<Reply, String> {
        let mut state = self.state();
        state.asked.push(request.clone());
        if state.broken {
            return error(503, "SERVICE_UNAVAILABLE", "");
        }
        let header = |name: &str| {
            let found = request.headers.iter().find(|(known, _)| *known == name);
            found.map_or("", |(_, value)| value.as_str())
        };
        let host = "https://api-m.sandbox.paypal.com";
        let path = request.address.strip_prefix(host).unwrap_or("");
        if path == "/v1/oauth2/token" {
            // `our-app:our-secret`.
            if header("Authorization") != "Basic b3VyLWFwcDpvdXItc2VjcmV0" {
                return reply(401, &json!({ "error": "invalid_client" }));
            }
            state.tokens += 1;
            let token = format!("token-{}", state.tokens);
            return reply(200, &json!({ "access_token": token, "expires_in": 31668 }));
        }
        let token = header("Authorization").strip_prefix("Bearer token-");
        let token: usize = token.and_then(|n| n.parse().ok()).unwrap_or(0);
        if token == 0 || token < state.oldest {
            return error(401, "AUTHENTICATION_FAILURE", "");
        }
        let request_id = header("PayPal-Request-Id").to_owned();
        if let Some(said) = state.shelf.answer(path, request, &request_id) {
            return said;
        }
        let Some(rest) = path.strip_prefix("/v2/checkout/orders") else {
            return error(404, "RESOURCE_NOT_FOUND", "");
        };
        let rest = rest.trim_start_matches('/');
        if request.method == Method::Get {
            return match state.orders.get(rest) {
                Some(kept) => reply(200, &shown(rest, kept)),
                None => error(404, "RESOURCE_NOT_FOUND", "INVALID_RESOURCE_ID"),
            };
        }
        if let Some(id) = rest.strip_suffix("/capture") {
            return StandIn::capture(&mut state, id);
        }
        let known = state.orders.iter();
        let mut known = known.filter(|(_, kept)| kept.request_id == request_id);
        if let Some((id, kept)) = known.next() {
            return reply(200, &shown(id, kept));
        }
        let order: Value = serde_json::from_str(&request.body).unwrap_or_default();
        let id = format!("ORDER{}", state.orders.len() + 1);
        let kept = Kept {
            request_id,
            unit: order["purchase_units"][0].clone(),
            status: "PAYER_ACTION_REQUIRED",
            capture: None,
        };
        let answer = shown(&id, &kept);
        state.orders.insert(id, kept);
        reply(200, &answer)
    }
}
