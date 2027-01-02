//! Google's servers, and Google Play on each player's device, for tests: made from Google's
//! documentation, and not from Google. [`Google`] is both, and a test holds a clone of it.
//!
//! What its documentation does not say, this makes up, and nothing may lean on: the words of
//! a refusal, and what becomes of a purchase that is consumed twice.

mod edits;
mod monthly;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use base64::prelude::{Engine, BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD};
use placewright_roles::{DeviceStore, StoreSaid, StoreSale};
use ring::signature::{UnparsedPublicKey, RSA_PKCS1_2048_8192_SHA256};
use serde_json::{json, Value};

use super::service::{API, GRANT, SCOPE, TOKENS};
use super::{alone, APP_ID, LICENCE_KEY, SERVICE_ACCOUNT};
use crate::fake_store::Goes;
use crate::{Asks, Method, Piece, Reply, Request, Settings, Took};

pub use edits::{marked, Shelf};
pub use monthly::Monthly;

/// The service accounts it knows: the game server's, which may see purchases, and the
/// developer's own, which may do everything. Both have keys of one private half.
pub const EMAIL: &str = "game@a-project.iam.gserviceaccount.com";
pub const ADMIN: &str = "wizard@a-project.iam.gserviceaccount.com";

/// Signs what Google says of a purchase, as with the private half of an app's key.
type Signs = Box<dyn Fn(&[u8]) -> String + Send>;

/// The text of the server's key file, with that private key.
pub fn key_file(pem: &str) -> String {
    key_file_of(EMAIL, pem)
}

/// The same of any account.
pub fn key_file_of(email: &str, pem: &str) -> String {
    json!({
        "type": "service_account", "project_id": "a-project", "private_key_id": "a-key",
        "private_key": pem, "client_email": email, "token_uri": TOKENS,
    })
    .to_string()
}

/// The settings of a hosted game and of one played alone.
pub fn settings(app: &str, key_file: &str, licence_key: &str) -> Settings {
    let all = [
        (APP_ID, app),
        (SERVICE_ACCOUNT, key_file),
        (LICENCE_KEY, licence_key),
    ];
    let given = all.into_iter().filter(|(_, value)| !value.is_empty());
    given
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect()
}

/// What Google keeps of a purchase.
#[derive(Clone, Debug)]
pub struct Purchase {
    pub app: String,
    pub product: String,
    pub account: String,
    pub order: String,
    /// `PURCHASED`, `PENDING` or `CANCELLED`.
    pub state: &'static str,
    pub consumed: bool,
    pub is_test: bool,
    pub quantity: u64,
    /// Google's own number of it, which a purchase for nothing has none of.
    pub number: Option<String>,
    device: u32,
}

#[derive(Default)]
struct State {
    apps: Vec<String>,
    /// The public half of the service account's key, as a `SubjectPublicKeyInfo`.
    account: Vec<u8>,
    signs: Option<Signs>,
    /// The access tokens it gave and still takes, each with whose it is.
    tokens: BTreeMap<String, String>,
    tokens_given: usize,
    purchases: BTreeMap<String, Purchase>,
    consumed: usize,
    asked: usize,
    prices: BTreeMap<String, String>,
    goes: Goes,
    sales: Vec<StoreSale>,
    down: bool,
    /// What every call is answered with instead: a status, a reason and a message.
    answers: Option<(u16, String, String)>,
    refuses_key: Option<String>,
    /// What each account may do: see purchases, and send products.
    may: BTreeMap<String, (bool, bool)>,
    /// Purchases that were pending and are not, each with the device it was made on, which
    /// is told.
    settled: Vec<(u32, String)>,
    loses_consume: bool,
    fails_consume: bool,
    /// Products by app and id.
    products: BTreeMap<(String, String), Value>,
    refuses: BTreeSet<String>,
    /// Every write of a product: what it was of, and the fields written.
    writes: Vec<(String, String)>,
    edits: edits::Edits,
    monthly: monthly::Shelf,
}

/// Google. See the module.
#[derive(Clone)]
pub struct Google(Arc<Mutex<State>>);

type Answer = (u16, Value);

fn refusal(status: u16, reason: &str, message: &str) -> Answer {
    let error = json!({
        "code": status, "message": message,
        "errors": [{ "reason": reason, "message": message, "domain": "androidpublisher" }],
    });
    (status, json!({ "error": error }))
}

impl Google {
    /// One that has these apps, and knows [`EMAIL`] by the public half of its key, in base64.
    /// `signs` is what it signs purchases with.
    pub fn new(
        apps: &[&str],
        account: &str,
        signs: impl Fn(&[u8]) -> String + Send + 'static,
    ) -> Google {
        Google(Arc::new(Mutex::new(State {
            apps: apps.iter().map(|app| (*app).to_owned()).collect(),
            account: BASE64_STANDARD.decode(account).unwrap_or_default(),
            signs: Some(Box::new(signs)),
            may: BTreeMap::from([
                (EMAIL.to_owned(), (true, false)),
                (ADMIN.to_owned(), (true, true)),
            ]),
            ..State::default()
        })))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What a device is told that products cost.
    pub fn prices(&self, prices: &[(&str, &str)]) {
        let prices = prices
            .iter()
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()));
        self.state().prices = prices.collect();
    }

    pub fn goes(&self, goes: Goes) {
        self.state().goes = goes;
    }

    /// Google Play on one player's device, as the first app sees it.
    pub fn on_device(&self, device: u32) -> Device {
        Device {
            google: self.clone(),
            device,
            says: Vec::new(),
        }
    }

    /// A purchase made on a device that its app was not told of: its token.
    pub fn sell(&self, device: u32, sale: &StoreSale) -> String {
        self.keep(device, sale, "PURCHASED")
    }

    fn keep(&self, device: u32, sale: &StoreSale, state: &'static str) -> String {
        let mut google = self.state();
        let number = google.purchases.len() + 1;
        // Google's tokens have dots and dashes in them.
        let token = format!("token.{number}-of_play");
        let purchase = Purchase {
            app: google.apps.first().cloned().unwrap_or_default(),
            product: sale.product.clone(),
            account: sale.account.clone(),
            order: sale.order.clone(),
            state,
            consumed: false,
            is_test: false,
            quantity: 1,
            number: Some(format!("GPA.{number}")),
            device,
        };
        google.purchases.insert(token.clone(), purchase);
        token
    }

    /// Changes what is kept of a purchase.
    pub fn change(&self, token: &str, change: impl FnOnce(&mut Purchase)) {
        if let Some(purchase) = self.state().purchases.get_mut(token) {
            change(purchase);
        }
    }

    /// A purchase that was pending is paid, or never will be. Its app is told if it is paid.
    pub fn settle(&self, token: &str, is_paid: bool) {
        let mut state = self.state();
        let Some(one) = state.purchases.get_mut(token) else {
            return;
        };
        one.state = if is_paid { "PURCHASED" } else { "CANCELLED" };
        let device = one.device;
        if is_paid {
            state.settled.push((device, token.to_owned()));
        }
    }

    fn said_of(&self, token: &str) -> StoreSaid {
        let order = self
            .state()
            .purchases
            .get(token)
            .map(|one| one.order.clone());
        StoreSaid::Purchase {
            order: order.unwrap_or_default(),
            token: self.handed(token),
        }
    }

    /// What a device hands in for a purchase as it stands now.
    pub fn handed(&self, token: &str) -> String {
        let state = self.state();
        let Some(one) = state.purchases.get(token) else {
            return String::new();
        };
        let mut said = json!({
            "packageName": one.app, "productId": one.product, "purchaseTime": 1,
            "purchaseState": match one.state { "PURCHASED" => 0, "CANCELLED" => 1, _ => 4 },
            "purchaseToken": token, "obfuscatedAccountId": one.account,
            "obfuscatedProfileId": one.order, "quantity": one.quantity, "acknowledged": false,
        });
        if let Some(number) = &one.number {
            said["orderId"] = json!(number);
        }
        let said = said.to_string();
        let signature = state.signs.as_ref().map(|signs| signs(said.as_bytes()));
        alone::handed(token, &said, &signature.unwrap_or_default())
    }

    pub fn break_down(&self, down: bool) {
        self.state().down = down;
    }

    /// Answers every call so, until told `None`.
    pub fn answers(&self, answer: Option<(u16, &str, &str)>) {
        let answer = answer.map(|(status, a, b)| (status, a.to_owned(), b.to_owned()));
        self.state().answers = answer;
    }

    /// Gives no access token, and says so.
    pub fn refuses_key(&self, error: &str) {
        self.state().refuses_key = Some(error.to_owned());
    }

    /// Whether an account may see purchases and send products. It may read the products all
    /// the while.
    pub fn allows(&self, email: &str, purchases: bool, products: bool) {
        let may = (purchases, products);
        self.state().may.insert(email.to_owned(), may);
    }

    /// Takes none of the access tokens it gave.
    pub fn forget_tokens(&self) {
        self.state().tokens.clear();
    }

    /// The next purchase is consumed, and who asked never hears that it is.
    pub fn lose_next_consume(&self) {
        self.state().loses_consume = true;
    }

    /// The next purchase is not consumed.
    pub fn fail_next_consume(&self) {
        self.state().fails_consume = true;
    }

    /// Takes no product of that id.
    pub fn refuses(&self, product: &str) {
        self.state().refuses.insert(product.to_owned());
    }

    /// Changes a product as its developer might in Play Console.
    pub fn change_product(&self, app: &str, id: &str, change: impl FnOnce(&mut Value)) {
        let key = (app.to_owned(), id.to_owned());
        change(self.state().products.entry(key).or_default());
    }

    pub fn product(&self, app: &str, id: &str) -> Option<Value> {
        let key = (app.to_owned(), id.to_owned());
        self.state().products.get(&key).cloned()
    }

    /// Every write of a product since this was last asked: its id and the fields.
    pub fn writes(&self) -> Vec<(String, String)> {
        std::mem::take(&mut self.state().writes)
    }

    pub fn sales(&self) -> Vec<StoreSale> {
        self.state().sales.clone()
    }

    pub fn consumed(&self) -> usize {
        self.state().consumed
    }

    pub fn asked(&self) -> usize {
        self.state().asked
    }

    pub fn tokens_given(&self) -> usize {
        self.state().tokens_given
    }
}

impl State {
    /// Gives an access token for a signed word, if all of it is as it must be.
    fn give_token(&mut self, body: &str) -> Answer {
        let no = |error: &str| (400, json!({ "error": error }));
        if let Some(error) = &self.refuses_key {
            return no(error);
        }
        let grant = format!("grant_type={}&assertion=", GRANT.replace(':', "%3A"));
        let Some(word) = body.strip_prefix(&grant) else {
            return no("unsupported_grant_type");
        };
        let parts: Vec<_> = word.split('.').collect();
        let [head, claims, signature] = parts[..] else {
            return no("invalid_request");
        };
        let bytes = |part: &str| BASE64_URL_SAFE_NO_PAD.decode(part).unwrap_or_default();
        let json = |part: &str| serde_json::from_slice::<Value>(&bytes(part)).unwrap_or_default();
        let (head, said) = (json(head), json(claims));
        let key = alone::rsa_of(&self.account).unwrap_or_default();
        let key = UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, key);
        let signed = &word[..word.len() - signature.len() - 1];
        let is_signed = key.verify(signed.as_bytes(), &bytes(signature)).is_ok();
        let email = said["iss"].as_str().unwrap_or_default();
        let [from, until] = ["iat", "exp"].map(|name| said[name].as_u64().unwrap_or(0));
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let now = now.map_or(0, |now| now.as_secs());
        let is_right = head["alg"] == "RS256"
            && head["typ"] == "JWT"
            && self.may.contains_key(email)
            && said["scope"] == SCOPE
            && said["aud"] == TOKENS
            && from.abs_diff(now) < 60
            && until > now
            && until - from <= 3600;
        if !is_signed || !is_right {
            return no("invalid_grant");
        }
        self.tokens_given += 1;
        let token = format!("ya29.{}", self.tokens_given);
        self.tokens.insert(token.clone(), email.to_owned());
        let said = json!({ "access_token": token, "expires_in": 3600, "token_type": "Bearer" });
        (200, said)
    }

    fn purchase(&mut self, app: &str, token: &str) -> Option<&mut Purchase> {
        let purchase = self.purchases.get_mut(token);
        purchase.filter(|purchase| purchase.app == app)
    }

    fn consume(&mut self, app: &str, path: &str) -> Result<Answer, String> {
        let (fails, loses) = (self.fails_consume, self.loses_consume);
        (self.fails_consume, self.loses_consume) = (false, false);
        if fails {
            return Ok(refusal(500, "backendError", "Internal error"));
        }
        let (product, token) = path.split_once("/tokens/").unwrap_or_default();
        let no = refusal(400, "invalid", "Invalid Value");
        let Some(purchase) = self.purchase(app, token) else {
            return Ok(no);
        };
        if purchase.product != product || purchase.state != "PURCHASED" || purchase.consumed {
            return Ok(no);
        }
        purchase.consumed = true;
        self.consumed += 1;
        match loses {
            true => Err("the connection was closed".to_owned()),
            false => Ok((204, Value::Null)),
        }
    }

    fn answer(&mut self, method: Method, app: &str, path: &str, body: &str) -> Answer {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let query: BTreeMap<_, _> = query.split('&').filter_map(|q| q.split_once('=')).collect();
        let body: Value = serde_json::from_str(body).unwrap_or_default();
        if let Some(token) = path.strip_prefix("purchases/productsv2/tokens/") {
            let no = refusal(
                404,
                "purchaseTokenNotFound",
                "The purchase token was not found.",
            );
            return self
                .purchase(app, token)
                .map_or(no, |one| (200, as_v2(one)));
        }
        match (method, path) {
            (Method::Get, "purchases/voidedpurchases") => (200, json!({})),
            (Method::Get, "oneTimeProducts") => self.list(app, &query),
            (Method::Post, "pricing:convertRegionPrices") => convert(&body["price"]),
            (Method::Get, _) => {
                let id = path.strip_prefix("oneTimeProducts/").unwrap_or_default();
                let product = self.products.get(&(app.to_owned(), id.to_owned()));
                let no = refusal(404, "notFound", "No such product.");
                product.map_or(no, |product| (200, product.clone()))
            }
            (Method::Patch, _) => match path.strip_prefix("onetimeproducts/") {
                Some(id) => self.patch(app, id, &query, body),
                None => refusal(404, "notFound", "No such method."),
            },
            (Method::Post, _) => {
                let id = path.strip_prefix("oneTimeProducts/");
                let id = id.and_then(|id| id.strip_suffix("/purchaseOptions:batchUpdateStates"));
                match id {
                    Some(id) => self.turn_on(app, id, &body),
                    None => refusal(404, "notFound", "No such method."),
                }
            }
            (Method::Put | Method::Delete, _) => refusal(404, "notFound", "No such method."),
        }
    }

    fn list(&self, app: &str, query: &BTreeMap<&str, &str>) -> Answer {
        // Two on a page, whatever was asked for, as the documentation lets it give fewer.
        const PAGE: usize = 2;
        let from = query.get("pageToken").and_then(|page| page.parse().ok());
        let from: usize = from.unwrap_or(0);
        let own = self.products.iter().filter(|((of, _), _)| of == app);
        let own: Vec<_> = own.map(|(_, product)| product).collect();
        let page: Vec<_> = own.iter().skip(from).take(PAGE).collect();
        // As Google answers for an app that has none yet: with nothing at all.
        if own.is_empty() {
            return (204, Value::Null);
        }
        let mut said = json!({ "oneTimeProducts": page });
        if own.len() > from + PAGE {
            said["nextPageToken"] = json!((from + PAGE).to_string());
        }
        (200, said)
    }

    fn patch(&mut self, app: &str, id: &str, query: &BTreeMap<&str, &str>, body: Value) -> Answer {
        let no = |message: &str| refusal(400, "invalidArgument", message);
        let first = id.bytes().next().unwrap_or(b'_');
        let is_id = (first.is_ascii_lowercase() || first.is_ascii_digit())
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.".contains(&b));
        if !is_id || self.refuses.contains(id) {
            return no("The product id is not valid.");
        }
        if body["packageName"] != app || body["productId"] != id {
            return no("The product is not the one of the address.");
        }
        if query.get("regionsVersion.version") != Some(&"2025%2F03") {
            return no("The version of the regions is not valid.");
        }
        let key = (app.to_owned(), id.to_owned());
        let fields = *query.get("updateMask").unwrap_or(&"");
        if !self.products.contains_key(&key) && query.get("allowMissing") != Some(&"true") {
            return refusal(404, "notFound", "No such product.");
        }
        let mut product = self.products.get(&key).cloned().unwrap_or_default();
        product["packageName"] = json!(app);
        product["productId"] = json!(id);
        product["regionsVersion"] = json!({ "version": "2025/03" });
        for field in fields.split(',') {
            let mut new = body[field].clone();
            if field == "purchaseOptions" {
                for option in new.as_array_mut().into_iter().flatten() {
                    let old = product[field].as_array().into_iter().flatten();
                    let id = &option["purchaseOptionId"];
                    let mut old = old.filter(|one| one["purchaseOptionId"] == *id);
                    // Its state is changed by another method alone.
                    let state = old.next().map(|one| one["state"].clone());
                    option["state"] = state.unwrap_or_else(|| json!("DRAFT"));
                }
            }
            product[field] = new;
        }
        let listings = product["listings"].as_array().map_or(&[][..], |all| all);
        let long = |one: &Value, name: &str| {
            let text = one[name].as_str().unwrap_or_default();
            text.chars().count()
        };
        let is_listing = |one: &Value| {
            (1..=55).contains(&long(one, "title")) && (1..=200).contains(&long(one, "description"))
        };
        if listings.is_empty() || !listings.iter().all(is_listing) {
            return no("The listing is not valid.");
        }
        self.writes.push((id.to_owned(), fields.to_owned()));
        self.products.insert(key, product.clone());
        (200, product)
    }

    fn turn_on(&mut self, app: &str, id: &str, body: &Value) -> Answer {
        let asked = &body["requests"][0]["activatePurchaseOptionRequest"];
        let product = self.products.get_mut(&(app.to_owned(), id.to_owned()));
        let options = product.and_then(|product| product["purchaseOptions"].as_array_mut());
        let mut options = options.into_iter().flatten();
        let option = options.find(|one| one["purchaseOptionId"] == asked["purchaseOptionId"]);
        match option {
            Some(option) if asked["packageName"] == app && asked["productId"] == id => {
                option["state"] = json!("ACTIVE");
                (200, json!({}))
            }
            _ => refusal(400, "invalidArgument", "No such purchase option."),
        }
    }
}

/// A `ProductPurchaseV2`.
fn as_v2(one: &Purchase) -> Value {
    let (not, done) = (
        "CONSUMPTION_STATE_YET_TO_BE_CONSUMED",
        "CONSUMPTION_STATE_CONSUMED",
    );
    let mut said = json!({
        "kind": "androidpublisher#productPurchaseV2",
        "productLineItem": [{ "productId": one.product, "productOfferDetails": {
            "quantity": one.quantity, "consumptionState": if one.consumed { done } else { not },
        } }],
        "purchaseStateContext": { "purchaseState": one.state },
        "obfuscatedExternalAccountId": one.account,
        "obfuscatedExternalProfileId": one.order,
    });
    if let Some(number) = &one.number {
        said["orderId"] = json!(number);
    }
    if one.is_test {
        said["testPurchaseContext"] = json!({ "fopType": "TEST" });
    }
    said
}

/// What a price in dollars is in three countries.
fn convert(price: &Value) -> Answer {
    let units = price["units"].as_str().and_then(|units| units.parse().ok());
    let nanos = price["nanos"].as_u64().unwrap_or(0);
    let (Some(units), true) = (units, price["currencyCode"] == "USD") else {
        return refusal(400, "invalidArgument", "The price is not valid.");
    };
    let units: u64 = units;
    let money = |code: &str, units: u64, nanos: u64| json!({ "currencyCode": code, "units": units.to_string(), "nanos": nanos });
    let dollars = money("USD", units, nanos);
    let yen = units * 150 + nanos / 10_000_000 * 3 / 2;
    (
        200,
        json!({
            "convertedRegionPrices": {
                "US": { "regionCode": "US", "price": dollars },
                "DE": { "regionCode": "DE", "price": money("EUR", units + 1, nanos) },
                "JP": { "regionCode": "JP", "price": money("JPY", yen, 0) },
            },
            "convertedOtherRegionsPrice": {
                "usdPrice": dollars, "eurPrice": money("EUR", units, nanos),
            },
            "regionVersion": { "version": "2025/03" },
        }),
    )
}

impl Asks for Google {
    fn ask(&self, request: &Request) -> Result<Reply, String> {
        let mut state = self.state();
        state.asked += 1;
        if state.down {
            return Err("the connection was closed".to_owned());
        }
        let reply = |(status, body): Answer| {
            let body = match body {
                Value::Null => String::new(),
                body => body.to_string(),
            };
            Ok(Reply { status, body })
        };
        if request.address == TOKENS {
            return reply(state.give_token(&request.body));
        }
        let by = request
            .headers
            .iter()
            .find(|(name, _)| *name == "Authorization");
        let token = by.and_then(|(_, by)| by.strip_prefix("Bearer "));
        let Some(email) = token.and_then(|token| state.tokens.get(token)) else {
            return reply(refusal(401, "authError", "Invalid Credentials"));
        };
        let (purchases, products) = state.may.get(email).copied().unwrap_or_default();
        if let Some((status, reason, message)) = &state.answers {
            return reply(refusal(*status, reason, message));
        }
        let path = request.address.strip_prefix(API).unwrap_or_default();
        let (app, path) = path.split_once('/').unwrap_or_default();
        if !state.apps.iter().any(|one| one == app) {
            let message = format!("No application was found for the given package name {app}.");
            return reply(refusal(404, "applicationNotFound", &message));
        }
        let is_of_releases = path.starts_with("edits") || path.starts_with("tracks/");
        if is_of_releases && !products {
            let message = "The caller does not have permission";
            return reply(refusal(403, "permissionDenied", message));
        }
        if is_of_releases {
            return reply(state.edits.answer(request.method, app, path, &request.body));
        }
        let of_purchases = path.starts_with("purchases/") || path.starts_with("orders");
        if of_purchases && !purchases {
            let message = "The current user has insufficient permissions.";
            return reply(refusal(401, "permissionDenied", message));
        }
        if !of_purchases && !products && request.method != Method::Get {
            let message = "The caller does not have permission";
            return reply(refusal(403, "PERMISSION_DENIED", message));
        }
        let consumes = path.strip_prefix("purchases/products/");
        if let Some(path) = consumes.and_then(|path| path.strip_suffix(":consume")) {
            return state.consume(app, path).and_then(reply);
        }
        if let Some(said) = state.of_monthly(app, path, &request.body) {
            return said.and_then(reply);
        }
        if let Some(said) = state.of_plans(request.method, app, path, &request.body) {
            return reply(said);
        }
        reply(state.answer(request.method, app, path, &request.body))
    }

    fn send(&self, piece: &Piece<'_>) -> Result<Took, String> {
        let is_file = piece.address.contains("/upload/");
        if !is_file {
            let body = String::from_utf8(piece.body.to_vec());
            return Ok(Took {
                reply: self.ask(&Request {
                    method: piece.method,
                    address: piece.address.to_owned(),
                    headers: piece.headers.to_vec(),
                    body: body.map_err(|_| "this is no text".to_owned())?,
                })?,
                location: None,
                range: None,
            });
        }
        let mut state = self.state();
        state.asked += 1;
        if state.down {
            return Err("the connection was closed".to_owned());
        }
        let by = piece
            .headers
            .iter()
            .find(|(name, _)| *name == "Authorization");
        let token = by.and_then(|(_, by)| by.strip_prefix("Bearer "));
        let email = token.and_then(|token| state.tokens.get(token));
        let may = email.and_then(|email| state.may.get(email).copied());
        let refused = match may {
            None => Some(refusal(401, "authError", "Invalid Credentials")),
            Some((_, false)) => Some(refusal(
                403,
                "permissionDenied",
                "The caller does not have permission",
            )),
            Some(_) => None,
        };
        Ok(match refused {
            Some(refused) => edits::took(refused),
            None => state.edits.take_file(piece),
        })
    }
}

/// See [`Google::on_device`].
pub struct Device {
    google: Google,
    device: u32,
    says: Vec<StoreSaid>,
}

impl Device {
    fn subscribe(&mut self, sale: &StoreSale) {
        let mut state = self.google.state();
        state.sales.push(sale.clone());
        let goes = state.goes;
        let order = sale.order.clone();
        let said = match goes {
            Goes::Open => return,
            Goes::Closed => StoreSaid::Closed { order },
            Goes::Failed => StoreSaid::Failed {
                order,
                why: "it is out of order".to_owned(),
            },
            Goes::Bought | Goes::Pending => {
                match state.subscribe(self.device, sale, goes == Goes::Pending) {
                    Ok(token) => StoreSaid::Purchase {
                        order,
                        token: alone::handed(&token, "{}", "unsigned"),
                    },
                    Err(why) => StoreSaid::Failed {
                        order,
                        why: why.to_owned(),
                    },
                }
            }
        };
        self.says.push(said);
    }
}

impl DeviceStore for Device {
    fn price(&mut self, product: &str, monthly: bool) {
        assert_eq!(product.starts_with("subscription"), monthly, "{product}");
        self.says.push(StoreSaid::Price {
            product: product.to_owned(),
            price: self.google.state().prices.get(product).cloned(),
        });
    }

    fn buy(&mut self, sale: &StoreSale) {
        if sale.monthly {
            return self.subscribe(sale);
        }
        let (goes, is_owned) = {
            let mut state = self.google.state();
            state.sales.push(sale.clone());
            let mut purchases = state.purchases.values();
            let is_owned = purchases.any(|one| {
                one.device == self.device
                    && one.product == sale.product
                    && !one.consumed
                    && one.state != "CANCELLED"
            });
            (state.goes, is_owned)
        };
        let order = sale.order.clone();
        let failed = |why: &str| StoreSaid::Failed {
            order: order.clone(),
            why: why.to_owned(),
        };
        let bought = |state| {
            let token = self.google.keep(self.device, sale, state);
            StoreSaid::Purchase {
                order: order.clone(),
                token: self.google.handed(&token),
            }
        };
        let said = match goes {
            _ if is_owned => failed("the player has bought it and it is not finished"),
            Goes::Open => return,
            Goes::Bought => bought("PURCHASED"),
            Goes::Pending => bought("PENDING"),
            Goes::Closed => StoreSaid::Closed { order },
            Goes::Failed => failed("it is out of order"),
        };
        self.says.push(said);
    }

    fn unfinished(&mut self) {
        let own: Vec<_> = {
            let state = self.google.state();
            let own = state.purchases.iter().filter(|(_, one)| {
                one.device == self.device && !one.consumed && one.state != "CANCELLED"
            });
            own.map(|(token, _)| token.clone()).collect()
        };
        let own = own.iter().map(|token| self.google.said_of(token));
        self.says.extend(own);
        let monthly = self.google.state().monthly_of(self.device);
        self.says.extend(monthly);
    }

    fn finish(&mut self, order: &str, token: &str) {
        let mut state = self.google.state();
        let token = alone::token_of(token).unwrap_or_default().to_owned();
        let Some(one) = state.purchases.get(&token).cloned() else {
            return;
        };
        if !one.consumed {
            let path = format!("{}/tokens/{token}", one.product);
            // No answer, or one that says it was not done: nothing is said.
            if !matches!(state.consume(&one.app, &path), Ok((204, _))) {
                return;
            }
        }
        drop(state);
        self.says.push(StoreSaid::Finished {
            order: order.to_owned(),
        });
    }

    fn poll(&mut self) -> Vec<StoreSaid> {
        let mut settled = std::mem::take(&mut self.google.state().settled);
        let others: Vec<_> = settled
            .extract_if(.., |(device, _)| *device != self.device)
            .collect();
        self.google.state().settled.extend(others);
        let own = settled.iter().map(|(_, token)| self.google.said_of(token));
        self.says.extend(own);
        let monthly = self.google.state().monthly_told(self.device);
        self.says.extend(monthly);
        std::mem::take(&mut self.says)
    }
}
