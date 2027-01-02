//! Google Play's subscriptions, for tests: each with a clock of the test's own, by which
//! Google renews it, tries a payment again that failed, and gives back what nobody
//! acknowledged. It is made from Google's page on the
//! [life of a subscription](https://developer.android.com/google/play/billing/lifecycle/subscriptions).

use std::collections::BTreeMap;

use placewright_roles::{month_after, write_time, StoreSaid, StoreSale};
use serde_json::{json, Value};

use super::{refusal, Answer, Google, State};
use crate::asks::Method;
use crate::google_play::{alone, PLAN};

const HOUR_MS: u64 = 60 * 60 * 1000;
const DAY_MS: u64 = 24 * HOUR_MS;

/// How long a renewal that failed is tried again while the player has it, and then while they
/// do not: what Google does with a monthly base plan that says nothing of it.
const GRACE_MS: u64 = 7 * DAY_MS;
const HOLD_MS: u64 = 53 * DAY_MS;

/// How long Google waits for a purchase to be acknowledged.
const ACKNOWLEDGED_MS: u64 = 3 * DAY_MS;

#[derive(Clone, Debug)]
struct Paid {
    id: String,
    at_ms: u64,
    state: &'static str,
}

/// What Google keeps of a subscription.
#[derive(Clone, Debug)]
pub struct Monthly {
    pub app: String,
    pub product: String,
    pub plan: String,
    pub account: String,
    pub order: String,
    pub is_test: bool,
    /// What comes after `SUBSCRIPTION_STATE_`.
    pub state: &'static str,
    pub acknowledged: bool,
    /// The older one this took the place of.
    pub linked: Option<String>,
    renews: bool,
    /// Whether the player asked for a pause after the month that is paid.
    pauses: bool,
    /// Whose Google account it is paid by, which the tests have one of for each device.
    device: u32,
    made_ms: u64,
    /// When the month that is next to be paid begins.
    due_ms: u64,
    until_ms: u64,
    /// When the state it is in is over.
    over_ms: u64,
    paid: Vec<Paid>,
}

impl Monthly {
    fn is_over(&self) -> bool {
        matches!(self.state, "EXPIRED" | "PENDING_PURCHASE_CANCELED")
    }

    fn pay(&mut self, number: usize, at_ms: u64) {
        let id = match self.paid.len() {
            0 => format!("GPA.{number}"),
            count => format!("GPA.{number}..{}", count - 1),
        };
        self.paid.push(Paid {
            id,
            at_ms,
            state: "PROCESSED",
        });
        self.state = "ACTIVE";
        self.due_ms = month_after(at_ms);
        self.until_ms = self.due_ms;
    }

    /// What comes of it in the hour that ends now.
    fn step(&mut self, number: usize, now: u64, refuses: bool) {
        if !self.acknowledged
            && matches!(self.state, "ACTIVE" | "CANCELED")
            && now >= self.made_ms + ACKNOWLEDGED_MS
        {
            return self.take_back(now);
        }
        match self.state {
            "CANCELED" if now >= self.until_ms => self.state = "EXPIRED",
            "ACTIVE" if now >= self.due_ms && self.pauses => {
                self.pauses = false;
                self.state = "PAUSED";
                self.over_ms = month_after(self.due_ms);
            }
            "ACTIVE" if now >= self.due_ms && refuses => {
                self.state = "IN_GRACE_PERIOD";
                self.over_ms = self.due_ms + GRACE_MS;
                self.until_ms = self.over_ms;
            }
            "ACTIVE" if now >= self.due_ms => self.pay(number, self.due_ms),
            "IN_GRACE_PERIOD" if !refuses => self.pay(number, self.due_ms),
            "IN_GRACE_PERIOD" if now >= self.over_ms => {
                self.state = "ON_HOLD";
                self.until_ms = self.over_ms;
                self.over_ms += HOLD_MS;
            }
            "ON_HOLD" if !refuses => self.pay(number, now),
            "ON_HOLD" if now >= self.over_ms => self.state = "EXPIRED",
            "PAUSED" if now >= self.over_ms && refuses => {
                self.state = "ON_HOLD";
                self.over_ms += HOLD_MS;
            }
            "PAUSED" if now >= self.over_ms => self.pay(number, now),
            _ => {}
        }
    }

    /// The last payment is given back, and the player has it no longer.
    fn take_back(&mut self, now: u64) {
        self.state = "EXPIRED";
        self.renews = false;
        self.until_ms = self.until_ms.min(now);
        if let Some(last) = self.paid.last_mut() {
            last.state = "REFUNDED";
        }
    }

    /// A `SubscriptionPurchaseV2`.
    fn shown(&self) -> Value {
        let acknowledged = match self.acknowledged {
            true => "ACKNOWLEDGEMENT_STATE_ACKNOWLEDGED",
            false => "ACKNOWLEDGEMENT_STATE_PENDING",
        };
        let mut said = json!({
            "kind": "androidpublisher#subscriptionPurchaseV2",
            "etag": "an-etag",
            "regionCode": "DE",
            "subscriptionState": format!("SUBSCRIPTION_STATE_{}", self.state),
            "acknowledgementState": acknowledged,
            "externalAccountIdentifiers": {
                "obfuscatedExternalAccountId": self.account,
                "obfuscatedExternalProfileId": self.order,
            },
            "lineItems": [{
                "productId": self.product,
                "autoRenewingPlan": { "autoRenewEnabled": self.renews },
                "offerDetails": { "basePlanId": self.plan },
            }],
        });
        if let Some(last) = self.paid.last() {
            said["startTime"] = json!(write_time(self.made_ms));
            said["lineItems"][0]["expiryTime"] = json!(write_time(self.until_ms));
            said["lineItems"][0]["latestSuccessfulOrderId"] = json!(last.id);
        }
        if let Some(linked) = &self.linked {
            said["linkedPurchaseToken"] = json!(linked);
        }
        if self.is_test {
            said["testPurchase"] = json!({});
        }
        said
    }
}

/// What Google knows of subscriptions.
#[derive(Default)]
pub(super) struct Shelf {
    /// What is sold, by app and id.
    sold: BTreeMap<(String, String), Value>,
    now_ms: u64,
    each: BTreeMap<String, Monthly>,
    refuses: bool,
    has_no_orders: bool,
    acknowledged: usize,
    cancelled: usize,
    /// The next call whose path ends so is done, and its answer never comes; or it fails.
    loses: Option<String>,
    fails: Option<String>,
    /// Those of a device that are new to its app.
    tells: Vec<(u32, String)>,
}

impl State {
    /// Answers a call on a subscription or an order; `None` for one on something else.
    pub(super) fn of_monthly(
        &mut self,
        app: &str,
        path: &str,
        body: &str,
    ) -> Option<Result<Answer, String>> {
        let ends = |end: &mut Option<String>| {
            let is = end.as_ref().is_some_and(|end| path.ends_with(end.as_str()));
            is.then(|| end.take()).is_some()
        };
        if ends(&mut self.monthly.fails) {
            return Some(Ok(refusal(500, "backendError", "Internal error")));
        }
        let said = if let Some(query) = path.strip_prefix("orders:batchGet?") {
            self.orders(app, query)
        } else if let Some(rest) = path.strip_prefix("purchases/subscriptionsv2/tokens/") {
            self.of_token(app, rest, body)
        } else {
            self.acknowledge(app, path.strip_prefix("purchases/subscriptions/")?)
        };
        if ends(&mut self.monthly.loses) {
            return Some(Err("the connection was closed".to_owned()));
        }
        Some(Ok(said))
    }

    /// Answers a call on what is sold; `None` for one on something else.
    pub(super) fn of_plans(
        &mut self,
        method: Method,
        app: &str,
        path: &str,
        body: &str,
    ) -> Option<Answer> {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let rest = path.strip_prefix("subscriptions")?;
        let mut body: Value = serde_json::from_str(body).unwrap_or_default();
        let id = rest.trim_start_matches('/');
        let (id, does) = id.split_once('/').unwrap_or((id, ""));
        let key = (app.to_owned(), id.to_owned());
        let no = |why: &str| Some(refusal(400, "invalidArgument", why));
        let missing = || Some(refusal(404, "notFound", "No such subscription."));
        match (method, id, does) {
            (Method::Get, "", "") => {
                let own = self.monthly.sold.iter().filter(|((of, _), _)| of == app);
                let own: Vec<_> = own.map(|(_, one)| one.clone()).collect();
                Some((200, json!({ "subscriptions": own })))
            }
            (Method::Get, _, "") => match self.monthly.sold.get(&key) {
                Some(one) => Some((200, one.clone())),
                None => missing(),
            },
            (Method::Patch, _, "") => {
                let is_right = query.contains("regionsVersion.version=2025%2F03")
                    && body["packageName"] == app
                    && body["productId"] == id
                    && id.len() <= 40;
                if !is_right || self.refuses.contains(id) {
                    return no("The subscription is not valid.");
                }
                let fields = query.split('&').find_map(|q| q.strip_prefix("updateMask="));
                let fields = fields.unwrap_or_default();
                let was = self.monthly.sold.get(&key).cloned();
                if was.is_none() && !query.contains("allowMissing=true") {
                    return missing();
                }
                let was = was.unwrap_or_default();
                let mut now = was.clone();
                now["packageName"] = json!(app);
                now["productId"] = json!(id);
                for plan in body["basePlans"].as_array_mut().into_iter().flatten() {
                    let old = was["basePlans"].as_array().into_iter().flatten();
                    let mut old = old.filter(|one| one["basePlanId"] == plan["basePlanId"]);
                    // Its state is changed by another method alone.
                    let state = old.next().map(|one| one["state"].clone());
                    plan["state"] = state.unwrap_or_else(|| json!("DRAFT"));
                    let prices = plan["regionalConfigs"].as_array().into_iter().flatten();
                    let has_prices = prices.clone().count() > 0
                        && prices
                            .clone()
                            .all(|one| one["price"]["currencyCode"].is_string());
                    if !has_prices {
                        return no("The prices are not valid.");
                    }
                }
                for field in fields.split(',') {
                    now[field] = body[field].clone();
                }
                self.writes.push((id.to_owned(), fields.to_owned()));
                self.monthly.sold.insert(key, now.clone());
                Some((200, now))
            }
            (Method::Post, _, does) => {
                let plan = does.strip_prefix("basePlans/");
                let plan = plan.and_then(|plan| plan.strip_suffix(":activate"));
                let sold = self.monthly.sold.get_mut(&key);
                let plans = sold.and_then(|sold| sold["basePlans"].as_array_mut());
                let mut plans = plans.into_iter().flatten();
                match plans.find(|one| one["basePlanId"].as_str() == plan) {
                    Some(plan) => {
                        plan["state"] = json!("ACTIVE");
                        Some((200, json!({ "productId": id })))
                    }
                    None => missing(),
                }
            }
            _ => missing(),
        }
    }

    fn monthly(&mut self, app: &str, token: &str) -> Option<&mut Monthly> {
        let one = self.monthly.each.get_mut(token);
        one.filter(|one| one.app == app)
    }

    fn of_token(&mut self, app: &str, rest: &str, body: &str) -> Answer {
        let (token, does) = rest.split_once(':').unwrap_or((rest, ""));
        let Some(one) = self.monthly(app, token) else {
            return refusal(
                404,
                "purchaseTokenNotFound",
                "The purchase token was not found.",
            );
        };
        if does.is_empty() {
            return (200, one.shown());
        }
        let body: Value = serde_json::from_str(body).unwrap_or_default();
        let kind = &body["cancellationContext"]["cancellationType"];
        let is_right = does == "cancel" && kind == "DEVELOPER_REQUESTED_STOP_PAYMENTS";
        if !is_right || !one.renews || one.is_over() {
            return refusal(
                400,
                "subscriptionInvalid",
                "The subscription cannot be cancelled.",
            );
        }
        one.renews = false;
        one.state = "CANCELED";
        self.monthly.cancelled += 1;
        (200, Value::Null)
    }

    fn acknowledge(&mut self, app: &str, path: &str) -> Answer {
        let path = path.strip_suffix(":acknowledge").unwrap_or_default();
        let (product, token) = path.split_once("/tokens/").unwrap_or_default();
        match self.monthly(app, token) {
            Some(one) if one.product == product && !one.is_over() && !one.paid.is_empty() => {
                let first = !std::mem::replace(&mut one.acknowledged, true);
                self.monthly.acknowledged += usize::from(first);
                (204, Value::Null)
            }
            _ => refusal(400, "invalid", "Invalid Value"),
        }
    }

    fn orders(&mut self, app: &str, query: &str) -> Answer {
        let mut orders = Vec::new();
        for name in query.split('&') {
            let name = name.strip_prefix("orderIds=").unwrap_or_default();
            let all = self.monthly.each.values().filter(|one| one.app == app);
            let mut all = all.flat_map(|one| one.paid.iter().map(move |paid| (one, paid)));
            let found = all.find(|(_, paid)| paid.id == name);
            let Some((one, paid)) = found.filter(|_| !self.monthly.has_no_orders) else {
                return refusal(404, "orderNotFound", "An order was not found.");
            };
            orders.push(json!({
                "orderId": paid.id,
                "state": paid.state,
                "createTime": write_time(paid.at_ms),
                "total": { "currencyCode": "EUR", "units": "4", "nanos": 990_000_000 },
                "lineItems": [{
                    "productId": one.product,
                    "subscriptionDetails": {
                        "basePlanId": one.plan,
                        "servicePeriodStartTime": write_time(paid.at_ms),
                        "servicePeriodEndTime": write_time(month_after(paid.at_ms)),
                    },
                }],
            }));
        }
        (200, json!({ "orders": orders }))
    }

    /// What a device says as it is asked to sell one: why it does not, or the token.
    pub(super) fn subscribe(
        &mut self,
        device: u32,
        sale: &StoreSale,
        is_pending: bool,
    ) -> Result<String, &'static str> {
        // One account of Google's has each subscription once.
        let own = self.monthly.each.iter_mut();
        let mut own = own.filter(|(_, one)| {
            one.device == device && one.product == sale.product && !one.is_over()
        });
        let mut linked = None;
        if let Some((token, one)) = own.next() {
            if one.state != "CANCELED" {
                return Err("the account has it already");
            }
            one.state = "EXPIRED";
            one.until_ms = self.monthly.now_ms;
            linked = Some(token.clone());
        }
        let number = self.monthly.each.len() + 1;
        let token = format!("monthly.{number}-of_play");
        let now = self.monthly.now_ms;
        let mut one = Monthly {
            app: self.apps.first().cloned().unwrap_or_default(),
            product: sale.product.clone(),
            plan: PLAN.to_owned(),
            account: sale.account.clone(),
            order: sale.order.clone(),
            is_test: false,
            state: "PENDING",
            acknowledged: false,
            linked,
            renews: true,
            pauses: false,
            device,
            made_ms: now,
            due_ms: now,
            until_ms: now,
            over_ms: 0,
            paid: Vec::new(),
        };
        if !is_pending {
            one.pay(number, now);
        }
        self.monthly.each.insert(token.clone(), one);
        Ok(token)
    }

    /// What the app on a device is told of its subscriptions: those that are not acknowledged.
    pub(super) fn monthly_of(&self, device: u32) -> Vec<StoreSaid> {
        let own = self.monthly.each.iter().filter(|(_, one)| {
            one.device == device && !one.acknowledged && matches!(one.state, "ACTIVE" | "CANCELED")
        });
        own.map(|(token, one)| said_of(token, one)).collect()
    }

    pub(super) fn monthly_told(&mut self, device: u32) -> Vec<StoreSaid> {
        let tells = self.monthly.tells.extract_if(.., |(of, _)| *of == device);
        let tells: Vec<_> = tells.collect();
        let each = tells.iter();
        each.filter_map(|(_, token)| Some(said_of(token, self.monthly.each.get(token)?)))
            .collect()
    }
}

fn said_of(token: &str, one: &Monthly) -> StoreSaid {
    StoreSaid::Purchase {
        order: one.order.clone(),
        token: alone::handed(token, "{}", "unsigned"),
    }
}

/// What a test does as Google, its players and their developer.
impl Google {
    /// Moves Google's clock on, by the hour, with all that comes of it.
    pub fn pass_to(&self, now_ms: u64) {
        let shelf = &mut self.state().monthly;
        if shelf.each.is_empty() {
            shelf.now_ms = now_ms;
        }
        while shelf.now_ms < now_ms {
            shelf.now_ms = (shelf.now_ms + HOUR_MS).min(now_ms);
            for (at, one) in shelf.each.values_mut().enumerate() {
                one.step(at + 1, shelf.now_ms, shelf.refuses);
            }
        }
    }

    /// Whether the players' payments are refused from now on.
    pub fn refuse_payments(&self, refuses: bool) {
        self.state().monthly.refuses = refuses;
    }

    /// Whether Google knows none of its orders by name, as it may be of those of a test.
    pub fn has_no_orders(&self, has_none: bool) {
        self.state().monthly.has_no_orders = has_none;
    }

    /// A subscription bought on a device that its app was not told of: its token.
    pub fn sell_monthly(&self, device: u32, sale: &StoreSale) -> String {
        let sold = self.state().subscribe(device, sale, false);
        sold.unwrap_or_else(|why| panic!("{why}"))
    }

    /// What the device hands in for one.
    pub fn handed_monthly(&self, token: &str) -> String {
        alone::handed(token, "{}", "unsigned")
    }

    /// Changes what is kept of one.
    pub fn change_monthly(&self, token: &str, change: impl FnOnce(&mut Monthly)) {
        let mut state = self.state();
        let one = state.monthly.each.get_mut(token);
        change(one.unwrap_or_else(|| panic!("there is no subscription {token}")));
    }

    /// One that was pending is paid, and its app is told.
    pub fn settle_monthly(&self, token: &str) {
        let mut state = self.state();
        let now = state.monthly.now_ms;
        let number = state.monthly.each.keys().position(|one| one == token);
        if let Some(one) = state.monthly.each.get_mut(token) {
            one.made_ms = now;
            one.pay(number.unwrap_or(0) + 1, now);
            let told = (one.device, token.to_owned());
            state.monthly.tells.push(told);
        }
    }

    /// The player cancels it in Google Play, and may take that back until it is over.
    pub fn cancel_there(&self, token: &str) {
        self.change_monthly(token, |one| {
            one.renews = false;
            one.state = "CANCELED";
        });
    }

    pub fn take_cancel_back(&self, token: &str) {
        self.change_monthly(token, |one| {
            assert_eq!(one.state, "CANCELED", "it is over");
            one.renews = true;
            one.state = "ACTIVE";
        });
    }

    /// The player has it rest for a month once the month that is paid is over.
    pub fn pause_there(&self, token: &str) {
        self.change_monthly(token, |one| one.pauses = true);
    }

    /// The developer gives the last payment back: the player keeps it, or has it no longer.
    pub fn refund_last(&self, token: &str, revokes: bool) {
        let now = self.state().monthly.now_ms;
        self.change_monthly(token, |one| match (revokes, one.paid.last_mut()) {
            (true, _) => one.take_back(now),
            (false, Some(last)) => last.state = "REFUNDED",
            _ => {}
        });
    }

    /// The next call whose path ends so is done, and its answer never comes.
    pub fn lose_next(&self, end: &str) {
        self.state().monthly.loses = Some(end.to_owned());
    }

    /// The next call whose path ends so is not done.
    pub fn fail_next(&self, end: &str) {
        self.state().monthly.fails = Some(end.to_owned());
    }

    /// Each subscription and how it stands, in the order they were bought.
    pub fn subscriptions(&self) -> Vec<(String, &'static str)> {
        let state = self.state();
        let each = state.monthly.each.iter();
        each.map(|(token, one)| (token.clone(), one.state))
            .collect()
    }

    pub fn is_acknowledged(&self, token: &str) -> bool {
        let state = self.state();
        state
            .monthly
            .each
            .get(token)
            .is_some_and(|one| one.acknowledged)
    }

    /// How many were acknowledged, and how many cancelled by a server.
    pub fn did_monthly(&self) -> (usize, usize) {
        let state = self.state();
        (state.monthly.acknowledged, state.monthly.cancelled)
    }

    /// A subscription as it is sold, and changing that as its developer may in Play Console.
    pub fn sold_monthly(&self, app: &str, id: &str) -> Option<Value> {
        let key = (app.to_owned(), id.to_owned());
        self.state().monthly.sold.get(&key).cloned()
    }

    pub fn change_sold_monthly(&self, app: &str, id: &str, change: impl FnOnce(&mut Value)) {
        let key = (app.to_owned(), id.to_owned());
        change(self.state().monthly.sold.entry(key).or_default());
    }

    /// How many months were paid and not given back.
    pub fn months_paid(&self) -> usize {
        let state = self.state();
        let paid = state.monthly.each.values().flat_map(|one| &one.paid);
        paid.filter(|one| one.state == "PROCESSED").count()
    }
}
