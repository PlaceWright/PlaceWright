//! Subscriptions, by PayPal's Catalog Products API and its Subscriptions API, both version 1.
//!
//! What is paid, and how often, is a plan of PayPal's, and a plan is of a product. Both are
//! made here when a player first subscribes, and found again after that: the product by a mark
//! in its description, and the plan among the product's own by what it costs. A plan is never
//! changed, so that no subscriber ever pays another price than the one they agreed to; another
//! price or currency is another plan.
//!
//! The player agrees on PayPal's page to go on, and not to begin: with `user_action` as
//! `CONTINUE` PayPal takes nothing until it is told to activate the subscription. A page that
//! was left open, and agreed to after the player began again, so charges nobody.

use placewright_roles::{
    read_time, subscription_text, write_time, Begun, Bill, Money, Stands, Subscription,
    SubscriptionId, Taken, Tend, Tended, Told, Went,
};
use serde_json::{json, Value};

use super::{is_good, text, wrong, AtWork, MOST_NAME, SANDBOX};
use crate::asks::{is_plain, Asks, Reply};

pub(super) const PRODUCTS: &str = "/v1/catalogs/products";
pub(super) const PLANS: &str = "/v1/billing/plans";
pub(super) const SUBSCRIPTIONS: &str = "/v1/billing/subscriptions";

/// How many products or plans are listed at once, which is PayPal's most, and how many pages of
/// them are gone through.
pub(super) const PAGE: usize = 20;
const MOST_PAGES: usize = 200;

/// How far back payments are asked for: money may be given back for 180 days.
const BACK_MS: u64 = 190 * DAY_MS;
const DAY_MS: u64 = 24 * 60 * 60 * 1000;

/// Comes before the plan in the terms of a subscription that moves no real money.
const TRIED: &str = "sandbox ";

/// Where a player ends up who is done on PayPal's page, for a client that named no page: PayPal
/// wants one.
const NO_PAGE: &str = "https://www.paypal.com/";

pub(super) fn said(reply: &Reply) -> Value {
    serde_json::from_str(&reply.body).unwrap_or_default()
}

fn money(amount: &Value) -> Option<Money> {
    Money::parse(text(amount, "/value"), text(amount, "/currency_code"))
}

/// Whether a plan is paid each month, for as long as it goes on, with this and nothing more.
fn is_plan_for(plan: &Value, amount: Money) -> bool {
    let cycles = plan["billing_cycles"].as_array().map(Vec::as_slice);
    let [cycle] = cycles.unwrap_or_default() else {
        return false;
    };
    let fee = &plan["payment_preferences"]["setup_fee"];
    let tax = text(plan, "/taxes/percentage");
    let is_none = |text: &str| text.bytes().all(|byte| matches!(byte, b'0' | b'.'));
    text(plan, "/status") == "ACTIVE"
        && plan["quantity_supported"] != json!(true)
        && is_none(text(fee, "/value"))
        && is_none(tax)
        && text(cycle, "/tenure_type") == "REGULAR"
        && text(cycle, "/frequency/interval_unit") == "MONTH"
        && cycle["frequency"]["interval_count"].as_u64().unwrap_or(1) == 1
        && cycle["total_cycles"].as_u64() == Some(0)
        && money(&cycle["pricing_scheme"]["fixed_price"]) == Some(amount)
}

impl<A: Asks> AtWork<A> {
    /// Goes through a list of PayPal's until something in it is `wanted`.
    fn listed(
        &mut self,
        path: &str,
        list: &str,
        mut wanted: impl FnMut(&mut Self, &Value) -> Result<bool, String>,
    ) -> Result<Option<String>, String> {
        for page in 1..=MOST_PAGES {
            let reply = self.call(&format!("{path}page_size={PAGE}&page={page}"), None)?;
            if !is_good(&reply) {
                return Err(wrong(&reply));
            }
            let said = said(&reply);
            let each = said[list].as_array().map(Vec::as_slice).unwrap_or_default();
            for one in each {
                let id = text(one, "/id");
                if is_plain(id) && wanted(self, one)? {
                    return Ok(Some(id.to_owned()));
                }
            }
            if each.len() < PAGE {
                break;
            }
        }
        Ok(None)
    }

    fn made(&mut self, path: &str, body: &Value, once: String) -> Result<String, String> {
        let reply = self.call(path, Some((body, once)))?;
        if !is_good(&reply) {
            return Err(wrong(&reply));
        }
        let id = text(&said(&reply), "/id").to_owned();
        match is_plain(&id) {
            true => Ok(id),
            false => Err("PayPal gave no id for what it made".to_owned()),
        }
    }

    /// The plan of a subscription at its price, which is made if there is none.
    fn plan(&mut self, bill: &Bill) -> Result<String, String> {
        let of = (bill.order.game.0, bill.item, bill.amount.amount());
        let of = (of.0, of.1, format!("{} {}", of.2, bill.amount.currency()));
        if let Some(plan) = self.plans.get(&of) {
            return Ok(plan.clone());
        }
        let id = subscription_text(bill.item);
        let mark = format!("Monthly subscription {id} of game {}", bill.order.game.0);
        let mut name: String = bill.name.chars().take(MOST_NAME).collect();
        if name.trim().is_empty() {
            name.clone_from(&id);
        }
        let product = self.listed(&format!("{PRODUCTS}?"), "products", |_, one| {
            Ok(text(one, "/description") == mark)
        })?;
        let product = match product {
            Some(product) => product,
            None => {
                let product = json!({ "name": name, "description": mark, "type": "DIGITAL" });
                let once = format!("product-{}-{}", bill.order.game.0, bill.item);
                self.made(PRODUCTS, &product, once)?
            }
        };
        let mut count = 0;
        let plans = format!("{PLANS}?product_id={product}&");
        let plan = self.listed(&plans, "plans", |this, one| {
            count += 1;
            // A list may leave out what each costs.
            if one["billing_cycles"].is_array() || text(one, "/status") != "ACTIVE" {
                return Ok(is_plan_for(one, bill.amount));
            }
            let reply = this.call(&format!("{PLANS}/{}", text(one, "/id")), None)?;
            match is_good(&reply) {
                true => Ok(is_plan_for(&said(&reply), bill.amount)),
                false => Err(wrong(&reply)),
            }
        })?;
        let plan = match plan {
            Some(plan) => plan,
            None => {
                let plan = json!({
                    "product_id": product,
                    "name": name,
                    "status": "ACTIVE",
                    "billing_cycles": [{
                        "tenure_type": "REGULAR",
                        "sequence": 1,
                        // For as long as it is not cancelled.
                        "total_cycles": 0,
                        "frequency": { "interval_unit": "MONTH", "interval_count": 1 },
                        "pricing_scheme": { "fixed_price": {
                            "currency_code": bill.amount.currency(),
                            "value": bill.amount.amount(),
                        } },
                    }],
                    "payment_preferences": {
                        // A month that was not paid was not had, and is not owed later.
                        "auto_bill_outstanding": false,
                        "payment_failure_threshold": 1,
                    },
                });
                // Two servers that find none at once ask for the same one.
                let price = bill.amount;
                let once = format!(
                    "plan-{}-{}-{}{}-{count}",
                    bill.order.game.0,
                    bill.item,
                    price.currency(),
                    price.parts
                );
                self.made(PLANS, &plan, once)?
            }
        };
        self.plans.insert(of, plan.clone());
        Ok(plan)
    }

    /// Makes a subscription for the player to agree to.
    pub(super) fn subscribe(&mut self, bill: &Bill) -> Result<Begun, String> {
        let plan = self.plan(bill)?;
        let back = bill.back.as_deref().unwrap_or(NO_PAGE);
        let subscription = json!({
            "plan_id": plan,
            "custom_id": bill.order.to_string(),
            "application_context": {
                "user_action": "CONTINUE",
                "shipping_preference": "NO_SHIPPING",
                "payment_method": { "payee_preferred": "IMMEDIATE_PAYMENT_REQUIRED" },
                "return_url": back,
                "cancel_url": back,
            },
        });
        let once = bill.order.unique.clone();
        let reply = self.call(SUBSCRIPTIONS, Some((&subscription, once)))?;
        if !is_good(&reply) {
            // The plan may have been ended on PayPal's site since it was found.
            self.plans.clear();
            return Err(wrong(&reply));
        }
        let said = said(&reply);
        let links = said["links"].as_array().map(Vec::as_slice);
        let mut links = links.unwrap_or_default().iter();
        let link = links.find(|link| text(link, "/rel") == "approve");
        let address = link.map_or("", |link| text(link, "/href")).to_owned();
        let payment = text(&said, "/id").to_owned();
        if !is_plain(&payment) || !address.starts_with("https://") {
            return Err("PayPal gave no page to agree on".to_owned());
        }
        let before = if self.host == SANDBOX { TRIED } else { "" };
        Ok(Begun::Terms {
            address,
            payment,
            terms: format!("{before}{plan}"),
        })
    }

    pub(super) fn tended(
        &mut self,
        id: &SubscriptionId,
        record: &Subscription,
        what: Tend,
        now_ms: u64,
    ) -> Result<Tended, String> {
        let name = record.begun.as_deref().unwrap_or_default();
        if !is_plain(name) {
            return Ok(Tended::Gone("PayPal names no subscription so".to_owned()));
        }
        let terms = record.terms.as_deref().unwrap_or_default();
        let (is_tried, plan) = match terms.strip_prefix(TRIED) {
            Some(plan) => (true, plan),
            None => (false, terms),
        };
        match (is_tried, self.host == SANDBOX) {
            (true, false) => {
                let why = "it was begun in PayPal's sandbox, where no real money is paid";
                return Ok(Tended::Gone(why.to_owned()));
            }
            // Its player is still charged, so it is not to be taken for one that is over.
            (false, true) => {
                let why = "it was begun for real money, and this server asks PayPal's sandbox";
                return Err(why.to_owned());
            }
            _ => {}
        }
        let order = format!("{}/{}/{}", id.game.0, id.user, record.unique);
        let mut now = match self.subscription(name, &order, plan, record)? {
            Ok(now) => now,
            Err(gone) => return Ok(Tended::Gone(gone)),
        };
        let status = text(&now, "/status").to_owned();
        let asks = match (what, status.as_str()) {
            (Tend::Begin, "APPROVED") => {
                Some(("activate", "The player agreed and the game began it."))
            }
            (Tend::Cancel, "ACTIVE" | "SUSPENDED") => {
                Some(("cancel", "The player cancelled it in the game."))
            }
            _ => None,
        };
        let mut is_cancelled = false;
        if let Some((does, reason)) = asks {
            let path = format!("{SUBSCRIPTIONS}/{name}/{does}");
            let body = json!({ "reason": reason });
            let reply = self.call(&path, Some((&body, format!("{does}-{}", record.unique))))?;
            let is_done = is_good(&reply);
            if !is_done && reply.status != 422 {
                return Err(wrong(&reply));
            }
            // Refused, it may be as it should be already.
            now = match self.subscription(name, &order, plan, record)? {
                Ok(now) => now,
                Err(gone) => return Ok(Tended::Gone(gone)),
            };
            if !is_done && text(&now, "/status") == status {
                return match what {
                    Tend::Begin => Ok(Tended::Gone(wrong(&reply))),
                    _ => Err(wrong(&reply)),
                };
            }
            is_cancelled = is_done && what == Tend::Cancel;
        }
        let stands = match text(&now, "/status") {
            _ if is_cancelled => Stands::Cancelled,
            "APPROVAL_PENDING" => Stands::Waiting,
            "APPROVED" => Stands::Agreed,
            "ACTIVE" => Stands::Active,
            "SUSPENDED" => Stands::Suspended,
            "CANCELLED" => Stands::Cancelled,
            "EXPIRED" => Stands::Over,
            other => return Err(format!("PayPal says the subscription is `{other}`")),
        };
        let billing = &now["billing_info"];
        let time = |at: &str| read_time(text(billing, at));
        let failed = time("/last_failed_payment/time");
        let failed = failed.is_some_and(|failed| time("/last_payment/time") < Some(failed));
        let payments = match stands {
            Stands::Waiting | Stands::Agreed => Vec::new(),
            _ => self.payments(name, record, now_ms)?,
        };
        Ok(Tended::Told(Told {
            stands,
            next_ms: time("/next_billing_time"),
            until_ms: None,
            failed,
            is_test: is_tried,
            payments,
            proof: None,
        }))
    }

    /// What PayPal says of a subscription, or why it is not the one of a record.
    fn subscription(
        &mut self,
        name: &str,
        order: &str,
        plan: &str,
        record: &Subscription,
    ) -> Result<Result<Value, String>, String> {
        let reply = self.call(&format!("{SUBSCRIPTIONS}/{name}"), None)?;
        // One that was paid may be of another account of the developer's, which goes on
        // charging for it.
        if reply.status == 404 && !record.was_paid {
            return Ok(Err(wrong(&reply)));
        }
        if !is_good(&reply) {
            return Err(wrong(&reply));
        }
        let said = said(&reply);
        if text(&said, "/custom_id") != order {
            return Ok(Err("PayPal's subscription is of something else".to_owned()));
        }
        // After that only PayPal's own page, where the player agrees, can have changed it.
        let is_other = text(&said, "/plan_id") != plan || said["plan_overridden"] == json!(true);
        if is_other && !record.was_paid {
            return Ok(Err("PayPal's subscription is on other terms".to_owned()));
        }
        Ok(Ok(said))
    }

    fn payments(
        &mut self,
        name: &str,
        record: &Subscription,
        now_ms: u64,
    ) -> Result<Vec<Taken>, String> {
        let back = now_ms.saturating_sub(BACK_MS);
        let from = back.min(record.heard_ms).max(record.made_ms);
        let (from, until) = (write_time(from.saturating_sub(DAY_MS)), write_time(now_ms));
        let path =
            format!("{SUBSCRIPTIONS}/{name}/transactions?start_time={from}&end_time={until}");
        let reply = self.call(&path, None)?;
        if !is_good(&reply) {
            return Err(wrong(&reply));
        }
        let said = said(&reply);
        let list = said["transactions"].as_array().map(Vec::as_slice);
        let taken = |one: &Value| {
            // What was given back may be there with an amount below nothing, which does not
            // read: the payment itself says that it was.
            let amount = money(&one["amount_with_breakdown"]["gross_amount"])?;
            let receipt = text(one, "/id");
            let is_all = record.amount.is_none_or(|owed| {
                record.was_paid
                    || (owed.currency() == amount.currency() && amount.parts >= owed.parts)
            });
            let went = match text(one, "/status") {
                "COMPLETED" | "PARTIALLY_REFUNDED" if is_all => Went::Paid,
                "REFUNDED" => Went::Refunded,
                "COMPLETED" | "PARTIALLY_REFUNDED" | "DECLINED" | "FAILED" => Went::Failed,
                // It is on its way.
                _ => return None,
            };
            is_plain(receipt).then(|| {
                Some(Taken {
                    receipt: receipt.to_owned(),
                    at_ms: read_time(text(one, "/time"))?,
                    amount: Some(amount),
                    went,
                })
            })?
        };
        Ok(list.unwrap_or_default().iter().filter_map(taken).collect())
    }
}

#[cfg(test)]
mod tests {
    use placewright_roles::{GameId, Goods, OrderId, Standing};

    use super::super::PayPal;
    use super::*;
    use crate::stand_in::{settings, StandIn};
    use crate::{Provider, Teller};

    fn at(text: &str) -> u64 {
        read_time(&format!("{text}T10:00:00Z")).unwrap()
    }

    fn bill(unique: &str, parts: u64) -> Bill {
        Bill {
            through: "paypal".to_owned(),
            order: OrderId {
                game: GameId(9),
                user: 42,
                unique: unique.to_owned(),
            },
            goods: Goods::Subscription,
            item: 7,
            name: "Gold club".to_owned(),
            amount: Money::new(parts, "USD").unwrap(),
            back: None,
        }
    }

    fn id() -> SubscriptionId {
        SubscriptionId {
            game: GameId(9),
            user: 42,
            item: 7,
        }
    }

    /// The record of a subscription that is begun now.
    fn begun(teller: &mut dyn Teller, bill: &Bill, made_ms: u64) -> Subscription {
        let Ok(Begun::Terms {
            address,
            payment,
            terms,
        }) = teller.begin(bill)
        else {
            panic!("it did not begin");
        };
        assert!(address.starts_with("https://"), "{address}");
        Subscription {
            unique: bill.order.unique.clone(),
            name: bill.name.clone(),
            through: "paypal".to_owned(),
            robux: 0,
            amount: Some(bill.amount),
            place: 1,
            made_ms,
            begun: Some(payment),
            terms: Some(terms),
            token: None,
            standing: Standing::Pending,
            to_cancel: false,
            is_orphan: false,
            failed: false,
            was_paid: false,
            next_ms: None,
            lasts_ms: None,
            heard_ms: 0,
            seen_ms: 0,
            payments: Vec::new(),
        }
    }

    fn told(said: Tended) -> Told {
        match said {
            Tended::Told(told) => told,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_plan_is_made_once_for_each_price() {
        let paypal = StandIn::default();
        let open = || PayPal.open(&settings(), Box::new(paypal.clone()));
        let (mut one, mut other) = (open(), open());
        let first = begun(&mut *one, &bill("a", 499), 0);
        assert_eq!(first.terms.as_deref(), Some("sandbox P-1"));
        for teller in [&mut one, &mut other] {
            begun(&mut **teller, &bill("b", 499), 0);
        }
        assert_eq!(paypal.plans(), (1, 1));
        let dearer = begun(&mut *other, &bill("c", 799), 0);
        assert_eq!(dearer.terms.as_deref(), Some("sandbox P-2"));
        assert_eq!(paypal.plans(), (1, 2));
        // Ended on PayPal's site, another takes its place once PayPal has said so.
        paypal.end_plans();
        assert!(one.begin(&bill("d", 499)).is_err());
        begun(&mut *one, &bill("d", 499), 0);
        assert_eq!(paypal.plans(), (1, 3));
        let plan = paypal.asked().into_iter();
        let mut plan = plan.filter(|one| one.address.ends_with("/plans") && !one.body.is_empty());
        let plan: Value = serde_json::from_str(&plan.next_back().unwrap().body).unwrap();
        assert!(is_plan_for(&plan, Money::new(499, "USD").unwrap()));
        assert_eq!(plan["payment_preferences"]["auto_bill_outstanding"], false);
    }

    #[test]
    fn nothing_is_charged_before_it_is_to_begin_and_then_once() {
        let paypal = StandIn::default();
        let mut teller = PayPal.open(&settings(), Box::new(paypal.clone()));
        let now = at("2027-01-31");
        paypal.pass_to(now);
        let mut record = begun(&mut *teller, &bill("a", 499), now);
        let mut ask = |record: &Subscription, what| teller.tend(&id(), record, what, now);
        assert_eq!(told(ask(&record, Tend::Look)).stands, Stands::Waiting);
        // Nobody agreed, so it cannot begin.
        assert_eq!(told(ask(&record, Tend::Begin)).stands, Stands::Waiting);
        paypal.agree("I-1");
        assert_eq!(told(ask(&record, Tend::Look)).stands, Stands::Agreed);
        assert_eq!(told(ask(&record, Tend::Cancel)).stands, Stands::Agreed);
        assert!(paypal.charged().is_empty());
        // The answer is lost after the money was taken.
        paypal.lose_next("/activate");
        assert!(matches!(ask(&record, Tend::Begin), Tended::Unknown(_)));
        let said = told(ask(&record, Tend::Begin));
        assert_eq!((said.stands, said.failed), (Stands::Active, false));
        assert_eq!(said.next_ms, Some(at("2027-02-28")));
        assert_eq!(said.payments.len(), 1);
        assert_eq!(said.payments[0].amount, Money::new(499, "USD"));
        assert_eq!(paypal.charged().len(), 1);
        record.hear(&said, now);
        let said = told(ask(&record, Tend::Cancel));
        assert_eq!((said.stands, said.payments.len()), (Stands::Cancelled, 1));
        assert_eq!(told(ask(&record, Tend::Cancel)).stands, Stands::Cancelled);
    }

    #[test]
    fn one_of_another_user_order_or_plan_is_not_taken_for_it() {
        let paypal = StandIn::default();
        let mut teller = PayPal.open(&settings(), Box::new(paypal.clone()));
        let record = begun(&mut *teller, &bill("a", 499), 0);
        begun(&mut *teller, &bill("b", 799), 0);
        paypal.agree("I-1");
        let mut ask =
            |id: &SubscriptionId, record: &Subscription| teller.tend(id, record, Tend::Begin, 1);
        let theirs = SubscriptionId { user: 43, ..id() };
        assert!(matches!(ask(&theirs, &record), Tended::Gone(_)));
        for change in [
            |one: &mut Subscription| one.unique = "b".to_owned(),
            |one: &mut Subscription| one.begun = Some("I-2".to_owned()),
            |one: &mut Subscription| one.begun = Some("I-9".to_owned()),
            |one: &mut Subscription| one.begun = Some("../x".to_owned()),
            |one: &mut Subscription| one.terms = Some("sandbox P-2".to_owned()),
        ] {
            let mut other = record.clone();
            change(&mut other);
            assert!(matches!(ask(&id(), &other), Tended::Gone(_)), "{other:?}");
        }
        assert!(paypal.charged().is_empty());
        // One that real money is paid for is not over because the sandbox is asked.
        let mut live = record.clone();
        live.terms = Some("P-1".to_owned());
        assert!(matches!(ask(&id(), &live), Tended::Unknown(_)));
        // Nor is one that was paid and is another account's.
        let mut gone = record;
        gone.begun = Some("I-9".to_owned());
        gone.was_paid = true;
        assert!(matches!(ask(&id(), &gone), Tended::Unknown(_)));
    }

    #[test]
    fn a_payment_that_fails_is_told_from_one_that_is_late() {
        let paypal = StandIn::default();
        let mut teller = PayPal.open(&settings(), Box::new(paypal.clone()));
        let now = at("2027-01-10");
        paypal.pass_to(now);
        let mut record = begun(&mut *teller, &bill("a", 499), now);
        paypal.agree("I-1");
        record.hear(&told(teller.tend(&id(), &record, Tend::Begin, now)), now);
        assert!(record.is_subscribed(now));
        paypal.refuse_payments(true);
        let now = at("2027-02-11");
        paypal.pass_to(now);
        let said = told(teller.tend(&id(), &record, Tend::Look, now));
        assert!(said.failed && said.stands == Stands::Active);
        record.hear(&said, now);
        assert!(!record.is_subscribed(now));
        // PayPal tries again after five days, and then it is paid.
        paypal.refuse_payments(false);
        let now = at("2027-02-16");
        paypal.pass_to(now);
        record.hear(&told(teller.tend(&id(), &record, Tend::Look, now)), now);
        assert!(record.is_subscribed(now));
        assert_eq!(record.paid_until_ms(), Some(at("2027-03-10")));
        // And once it was tried for the last time, it is no longer.
        paypal.refuse_payments(true);
        let now = at("2027-03-25");
        paypal.pass_to(now);
        let said = told(teller.tend(&id(), &record, Tend::Look, now));
        assert_eq!(said.stands, Stands::Suspended);
        paypal.break_down(true);
        let said = teller.tend(&id(), &record, Tend::Look, now);
        assert!(matches!(said, Tended::Unknown(_)));
    }
}
