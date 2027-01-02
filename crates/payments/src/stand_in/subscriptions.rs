//! PayPal's side of subscriptions, for tests: products, plans and subscriptions as the Catalog
//! Products and the Subscriptions APIs document them, by a clock of the test's own.

use placewright_roles::{month_after, write_time, Money};
use serde_json::{json, Value};

use super::{error, reply, StandIn};
use crate::asks::{Method, Reply, Request};

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

/// How long after a payment failed it is tried again, and how often for one month.
const RETRY_MS: u64 = 5 * DAY_MS;
const RETRIES: u32 = 2;

struct Plan {
    id: String,
    request_id: String,
    body: Value,
}

struct Payment {
    id: String,
    status: &'static str,
    at_ms: u64,
}

struct Subscribed {
    id: String,
    request_id: String,
    plan: String,
    custom_id: String,
    status: &'static str,
    /// When the month that is next to be paid begins, and when that is tried next.
    due_ms: u64,
    try_ms: u64,
    tries: u32,
    failed_ms: Option<u64>,
    payments: Vec<Payment>,
}

/// What the stand-in knows of subscriptions.
#[derive(Default)]
pub(super) struct Shelf {
    now_ms: u64,
    products: Vec<Plan>,
    plans: Vec<Plan>,
    each: Vec<Subscribed>,
    refuses: bool,
    taken: usize,
    activations: usize,
    /// The next call whose path ends so is done, and its answer never comes.
    loses: Option<String>,
}

impl Shelf {
    fn charge(&mut self, at: usize) {
        let (now, refuses) = (self.now_ms, self.refuses);
        self.taken += 1;
        let one = &mut self.each[at];
        let status = if refuses { "DECLINED" } else { "COMPLETED" };
        one.payments.push(Payment {
            id: format!("PAID-{}", self.taken),
            status,
            at_ms: now,
        });
        if !refuses {
            one.due_ms = month_after(one.due_ms);
            one.try_ms = one.due_ms;
            one.tries = 0;
        } else {
            one.failed_ms = Some(now);
            one.tries += 1;
            one.try_ms = now + RETRY_MS;
            if one.tries > RETRIES {
                one.status = "SUSPENDED";
            }
        }
    }

    fn shown(&self, one: &Subscribed) -> Value {
        let mut billing = json!({ "failed_payments_count": one.tries });
        let paid = one.payments.iter().rev();
        let mut paid = paid.filter(|payment| payment.status != "DECLINED");
        if let Some(paid) = paid.next() {
            billing["last_payment"] = json!({ "time": write_time(paid.at_ms) });
        }
        if let Some(failed) = one.failed_ms {
            billing["last_failed_payment"] = json!({ "time": write_time(failed) });
        }
        if one.status == "ACTIVE" {
            billing["next_billing_time"] = json!(write_time(one.due_ms));
        }
        let page = format!(
            "https://www.sandbox.paypal.com/webapps/billing/subscriptions?ba_token={}",
            one.id
        );
        json!({
            "id": one.id,
            "status": one.status,
            "plan_id": one.plan,
            "custom_id": one.custom_id,
            "plan_overridden": false,
            "billing_info": billing,
            "links": [{ "rel": "approve", "href": page, "method": "GET" }],
        })
    }

    fn price(&self, plan: &str) -> Value {
        let plan = self.plans.iter().find(|one| one.id == plan);
        plan.map_or(Value::Null, |plan| {
            plan.body["billing_cycles"][0]["pricing_scheme"]["fixed_price"].clone()
        })
    }

    /// Makes a product or a plan, once for each request id.
    fn make(list: &mut Vec<Plan>, before: &str, request_id: &str, body: Value) -> Value {
        let known = list.iter().find(|one| one.request_id == request_id);
        if let Some(known) = known {
            return known.body.clone();
        }
        let mut body = body;
        // A product may be given an id by who makes it.
        let given = body["id"].as_str().map(str::to_owned);
        let id = given.unwrap_or_else(|| format!("{before}{}", list.len() + 1));
        body["id"] = json!(id);
        list.push(Plan {
            id,
            request_id: request_id.to_owned(),
            body: body.clone(),
        });
        body
    }

    /// A page of a list, as the query of `path` asks for it.
    fn page(path: &str, name: &str, each: Vec<Value>) -> Result<Reply, String> {
        let number = |key: &str| {
            let (_, rest) = path.split_once(&format!("{key}="))?;
            let digits = rest.split('&').next()?;
            digits.parse::<usize>().ok()
        };
        let (size, page) = (number("page_size"), number("page"));
        let (Some(size @ 1..=20), Some(page @ 1..)) = (size, page) else {
            return error(400, "INVALID_REQUEST", "INVALID_PARAMETER_VALUE");
        };
        let each: Vec<_> = each
            .into_iter()
            .skip((page - 1) * size)
            .take(size)
            .collect();
        let mut said = json!({});
        said[name] = json!(each);
        reply(200, &said)
    }

    /// The list of subscriptions, which says less of each than asking for one does.
    fn listed(&self, query: &str) -> Result<Reply, String> {
        let asked = |key: &str| {
            let (_, rest) = query.split_once(&format!("{key}=")).unwrap_or_default();
            let all = rest.split('&').next().unwrap_or_default().split(',');
            all.map(str::to_owned).collect::<Vec<_>>()
        };
        let (plans, statuses) = (asked("plan_ids"), asked("statuses"));
        let each = self.each.iter();
        let each = each.filter(|one| {
            plans.contains(&one.plan) && statuses.iter().any(|status| status == one.status)
        });
        let each = each.map(|one| json!({ "id": one.id, "status": one.status }));
        Shelf::page(query, "subscriptions", each.collect())
    }

    fn of_subscription(
        &mut self,
        rest: &str,
        request: &Request,
        request_id: &str,
    ) -> Result<Reply, String> {
        let body: Value = serde_json::from_str(&request.body).unwrap_or_default();
        if rest.is_empty() && request.method == Method::Post {
            let known = self.each.iter().find(|one| one.request_id == request_id);
            if let Some(known) = known {
                return reply(200, &self.shown(known));
            }
            let plan = body["plan_id"].as_str().unwrap_or_default();
            let context = &body["application_context"];
            let has = |key: &str| context[key].as_str().is_some_and(|url| !url.is_empty());
            let is_sold = self
                .plans
                .iter()
                .any(|one| one.id == plan && one.body["status"] == "ACTIVE");
            if !is_sold || !has("return_url") || !has("cancel_url") {
                return error(400, "INVALID_REQUEST", "INVALID_PARAMETER_VALUE");
            }
            assert_eq!(
                context["user_action"], "CONTINUE",
                "it would begin by itself"
            );
            let made = Subscribed {
                id: format!("I-{}", self.each.len() + 1),
                request_id: request_id.to_owned(),
                plan: plan.to_owned(),
                custom_id: body["custom_id"].as_str().unwrap_or_default().to_owned(),
                status: "APPROVAL_PENDING",
                due_ms: 0,
                try_ms: 0,
                tries: 0,
                failed_ms: None,
                payments: Vec::new(),
            };
            let shown = self.shown(&made);
            self.each.push(made);
            return reply(201, &shown);
        }
        let (id, does) = rest.split_once('/').unwrap_or((rest, ""));
        let Some(at) = self.each.iter().position(|one| one.id == id) else {
            return error(404, "RESOURCE_NOT_FOUND", "INVALID_RESOURCE_ID");
        };
        let wrong = || error(422, "UNPROCESSABLE_ENTITY", "SUBSCRIPTION_STATUS_INVALID");
        match (request.method, does.split('?').next().unwrap_or_default()) {
            (Method::Get, "") => reply(200, &self.shown(&self.each[at])),
            (Method::Get, "transactions") => {
                let time = |key: &str| {
                    let (_, rest) = does.split_once(&format!("{key}="))?;
                    placewright_roles::read_time(rest.split('&').next()?)
                };
                let (Some(from), Some(until)) = (time("start_time"), time("end_time")) else {
                    return error(400, "INVALID_REQUEST", "MISSING_REQUIRED_PARAMETER");
                };
                let one = &self.each[at];
                let price = self.price(&one.plan);
                let each = one.payments.iter();
                let each = each.filter(|one| (from..=until).contains(&one.at_ms));
                let each = each.map(|one| {
                    json!({
                        "id": one.id,
                        "status": one.status,
                        "time": write_time(one.at_ms),
                        "amount_with_breakdown": { "gross_amount": price },
                    })
                });
                reply(200, &json!({ "transactions": each.collect::<Vec<_>>() }))
            }
            (Method::Post, "activate") => {
                if self.each[at].status != "APPROVED" {
                    return wrong();
                }
                self.activations += 1;
                let one = &mut self.each[at];
                one.status = "ACTIVE";
                one.due_ms = self.now_ms;
                self.charge(at);
                reply(204, &Value::Null)
            }
            (Method::Post, "cancel") => {
                if !matches!(self.each[at].status, "ACTIVE" | "SUSPENDED") {
                    return wrong();
                }
                self.each[at].status = "CANCELLED";
                reply(204, &Value::Null)
            }
            _ => error(404, "RESOURCE_NOT_FOUND", ""),
        }
    }

    /// Answers a call, if it is of these APIs.
    pub(super) fn answer(
        &mut self,
        path: &str,
        request: &Request,
        request_id: &str,
    ) -> Option<Result<Reply, String>> {
        let body = || serde_json::from_str::<Value>(&request.body).unwrap_or_default();
        let is_post = request.method == Method::Post;
        let bodies = |list: &[Plan]| list.iter().map(|one| one.body.clone()).collect::<Vec<_>>();
        let said = if let Some(rest) = path.strip_prefix("/v1/catalogs/products") {
            match is_post {
                true => {
                    let made = Shelf::make(&mut self.products, "PROD-", request_id, body());
                    reply(201, &made)
                }
                false if rest.starts_with('/') => {
                    let mut all = self.products.iter();
                    match all.find(|one| one.id == rest[1..]) {
                        Some(product) => reply(200, &product.body),
                        None => error(404, "RESOURCE_NOT_FOUND", "INVALID_RESOURCE_ID"),
                    }
                }
                false => Shelf::page(rest, "products", bodies(&self.products)),
            }
        } else if let Some(rest) = path.strip_prefix("/v1/billing/plans") {
            if is_post {
                let body = body();
                let product = body["product_id"].clone();
                if !self.products.iter().any(|one| product == *one.id) {
                    return Some(error(404, "RESOURCE_NOT_FOUND", "INVALID_RESOURCE_ID"));
                }
                reply(201, &Shelf::make(&mut self.plans, "P-", request_id, body))
            } else if let Some(id) = rest.strip_prefix('/') {
                match self.plans.iter().find(|one| one.id == id) {
                    Some(plan) => reply(200, &plan.body),
                    None => error(404, "RESOURCE_NOT_FOUND", "INVALID_RESOURCE_ID"),
                }
            } else {
                let mut each = bodies(&self.plans);
                each.retain(|plan| {
                    let product = plan["product_id"].as_str().unwrap_or_default();
                    rest.contains(&format!("product_id={product}&"))
                });
                // A list says less of each than asking for one does.
                for plan in &mut each {
                    if let Some(plan) = plan.as_object_mut() {
                        plan.remove("billing_cycles");
                    }
                }
                Shelf::page(rest, "plans", each)
            }
        } else {
            let rest = path.strip_prefix("/v1/billing/subscriptions")?;
            if rest.starts_with('?') {
                return Some(self.listed(rest));
            }
            self.of_subscription(rest.trim_start_matches('/'), request, request_id)
        };
        let is_lost = |end: &String| is_post && path.ends_with(end.as_str());
        if self.loses.as_ref().is_some_and(is_lost) {
            self.loses = None;
            return Some(Err("the connection was closed".to_owned()));
        }
        Some(said)
    }
}

/// What a test does as PayPal, its subscribers and its developer.
impl StandIn {
    fn subscriber(&self, id: &str, change: impl FnOnce(&mut Subscribed)) {
        let mut state = self.state();
        let one = state.shelf.each.iter_mut().find(|one| one.id == id);
        change(one.unwrap_or_else(|| panic!("there is no subscription {id}")));
    }

    /// Moves PayPal's clock on, and takes each payment that is due until then.
    pub fn pass_to(&self, now_ms: u64) {
        let shelf = &mut self.state().shelf;
        loop {
            let due = shelf.each.iter().enumerate();
            let due = due.filter(|(_, one)| one.status == "ACTIVE" && one.try_ms <= now_ms);
            let Some((at, when)) = due
                .map(|(at, one)| (at, one.try_ms))
                .min_by_key(|(_, when)| *when)
            else {
                break;
            };
            shelf.now_ms = when;
            shelf.charge(at);
        }
        shelf.now_ms = now_ms;
    }

    /// What PayPal's clock says.
    pub fn now_ms(&self) -> u64 {
        self.state().shelf.now_ms
    }

    /// Whether the subscribers' payments are refused from now on.
    pub fn refuse_payments(&self, refuses: bool) {
        self.state().shelf.refuses = refuses;
    }

    /// The player agrees on PayPal's page to a subscription.
    pub fn agree(&self, id: &str) {
        self.subscriber(id, |one| {
            if one.status == "APPROVAL_PENDING" {
                one.status = "APPROVED";
            }
        });
    }

    /// The player cancels on PayPal's own site.
    pub fn cancel_there(&self, id: &str) {
        self.subscriber(id, |one| one.status = "CANCELLED");
    }

    /// The developer gives the last payment back.
    pub fn refund_last(&self, id: &str) {
        self.subscriber(id, |one| {
            let mut paid = one.payments.iter_mut().rev();
            if let Some(paid) = paid.find(|one| one.status == "COMPLETED") {
                paid.status = "REFUNDED";
            }
        });
    }

    /// The developer ends a plan on PayPal's site: nobody can subscribe to it any more.
    pub fn end_plans(&self) {
        for plan in &mut self.state().shelf.plans {
            plan.body["status"] = json!("INACTIVE");
        }
    }

    /// The next call to a path that ends so is done, and its answer never comes.
    pub fn lose_next(&self, end: &str) {
        self.state().shelf.loses = Some(end.to_owned());
    }

    /// Each subscription and how it stands, in the order they were made.
    pub fn subscriptions(&self) -> Vec<(String, &'static str)> {
        let state = self.state();
        let each = state.shelf.each.iter();
        each.map(|one| (one.id.clone(), one.status)).collect()
    }

    /// How many products and plans there are.
    pub fn plans(&self) -> (usize, usize) {
        let shelf = &self.state().shelf;
        (shelf.products.len(), shelf.plans.len())
    }

    /// Every payment that was taken from subscribers, and not given back.
    pub fn charged(&self) -> Vec<Money> {
        let state = self.state();
        let shelf = &state.shelf;
        let each = shelf.each.iter().flat_map(|one| {
            let paid = one.payments.iter();
            let paid = paid.filter(|payment| payment.status == "COMPLETED");
            paid.map(|_| shelf.price(&one.plan))
        });
        each.filter_map(|price| {
            Money::parse(price["value"].as_str()?, price["currency_code"].as_str()?)
        })
        .collect()
    }
}
