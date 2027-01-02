//! The subscriptions of a hosted game, which its server asks Google about, acknowledges and
//! cancels.
//!
//! Google renews a subscription by itself, says until when its player has it, and lets them
//! pause it, cancel it and take that back in Google Play. Only the token of the purchase, which
//! the player's device hands in, tells one from another: whose it is, and what it is to, is in
//! what Google says of it.
//!
//! <https://developer.android.com/google/play/billing/lifecycle/subscriptions>

use placewright_roles::{
    read_time, Goods, Money, OrderId, Stands, Subscription, SubscriptionId, Taken, Tend, Tended,
    Told, Went,
};
use serde_json::{json, Value};

use super::service::{is_no_app, said, Of};
use super::teller::Hosted;
use super::{account_of, alone, GooglePlay, PLAN};
use crate::asks::{Method, Reply};
use crate::Provider;

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

/// How far back the payments are asked after that are known: money may be given back long
/// after it was taken.
const BACK_MS: u64 = 190 * DAY_MS;

/// How long after its end Google still knows a subscription by its token.
const KNOWN_MS: u64 = 60 * DAY_MS;

/// What Google's names for its orders begin with.
const ORDER: &str = "GPA.";

/// What Google says of a subscription that is the one of a record.
struct Now {
    state: String,
    renews: bool,
    is_acknowledged: bool,
    is_test: bool,
    started_ms: Option<u64>,
    until_ms: Option<u64>,
    /// Google's name for the last payment that went through.
    order: String,
}

impl Now {
    /// Reads a `SubscriptionPurchaseV2`. `Err` is why it is not this user's subscription to
    /// this.
    fn read(said: &Value, product: &str, account: &str) -> Result<Now, String> {
        let items = said["lineItems"].as_array().map_or(&[][..], |items| items);
        let [item] = items else {
            return Err("the purchase is not of one subscription".to_owned());
        };
        let text = |of: &Value| of.as_str().unwrap_or_default().to_owned();
        let time = |of: &Value| of.as_str().and_then(read_time);
        let owner = text(&said["externalAccountIdentifiers"]["obfuscatedExternalAccountId"]);
        let why = if owner.is_empty() {
            "the purchase names no player: it was made outside the game. It is not acknowledged, \
             and Google refunds it after 3 days"
        } else if owner != account {
            "the purchase is of another player"
        } else if item["productId"] != product {
            "the purchase is of another subscription"
        } else if item["offerDetails"]["basePlanId"] != PLAN
            || !item["autoRenewingPlan"].is_object()
        {
            "the purchase is on another base plan than the monthly one"
        } else {
            return Ok(Now {
                state: text(&said["subscriptionState"])
                    .trim_start_matches("SUBSCRIPTION_STATE_")
                    .to_owned(),
                renews: item["autoRenewingPlan"]["autoRenewEnabled"] == json!(true),
                is_acknowledged: said["acknowledgementState"]
                    == "ACKNOWLEDGEMENT_STATE_ACKNOWLEDGED",
                is_test: said["testPurchase"].is_object(),
                started_ms: time(&said["startTime"]),
                until_ms: time(&item["expiryTime"]),
                order: text(&item["latestSuccessfulOrderId"]),
            });
        };
        Err(why.to_owned())
    }

    /// How it stands. `Err` is a state that is not known here.
    fn stands(&self) -> Result<Stands, String> {
        Ok(match self.state.as_str() {
            "PENDING" => Stands::Waiting,
            // It renews no more, whichever of the two Google says first.
            "ACTIVE" | "IN_GRACE_PERIOD" if !self.renews => Stands::Cancelled,
            "ACTIVE" | "IN_GRACE_PERIOD" => Stands::Active,
            "ON_HOLD" | "PAUSED" => Stands::Suspended,
            "CANCELED" => Stands::Cancelled,
            "EXPIRED" | "PENDING_PURCHASE_CANCELED" => Stands::Over,
            other => return Err(format!("Google Play says the subscription is `{other}`")),
        })
    }

    fn has_failed(&self) -> bool {
        matches!(self.state.as_str(), "IN_GRACE_PERIOD" | "ON_HOLD")
    }
}

impl Hosted {
    /// Does what is asked for a record's subscription, and says how it stands then. `Err` is why
    /// that is not known.
    pub(super) fn tended(
        &mut self,
        id: &SubscriptionId,
        record: &Subscription,
        what: Tend,
        now_ms: u64,
    ) -> Result<Tended, String> {
        let Some(handed) = record.token.as_deref() else {
            // Nothing was bought for it yet.
            return Ok(Tended::Told(Told {
                stands: Stands::Waiting,
                next_ms: None,
                until_ms: None,
                failed: false,
                is_test: false,
                payments: Vec::new(),
                proof: None,
            }));
        };
        let Some(token) = alone::token_of(handed) else {
            return Ok(Tended::Gone("it is no token of Google Play's".to_owned()));
        };
        let product = GooglePlay.product(Goods::Subscription, id.item);
        let product = product.unwrap_or_default();
        let account = account_of(&OrderId {
            game: id.game,
            user: id.user,
            unique: String::new(),
        });
        let path = format!("purchases/subscriptionsv2/tokens/{token}");
        let mut found = None;
        for app in self.apps.clone() {
            let reply = self.asked(Method::Get, &app, &path, None)?;
            match reply.status {
                200 => {
                    found = Some((app, said(&reply)));
                    break;
                }
                404 if is_no_app(&reply) => return Err(self.why(&reply, &app)),
                // Not of this app; or of none, or too old for Google to know.
                400 | 404 | 410 => {}
                _ => return Err(self.why(&reply, &app)),
            }
        }
        // What was paid for may be of an app whose id the server is not given any more, and its
        // player is still charged.
        let gone = |why: String| {
            let is_old = record.lasts_ms.is_some_and(|ms| now_ms > ms + KNOWN_MS);
            match record.was_paid && !is_old {
                true => Err(why),
                false => Ok(Tended::Gone(why)),
            }
        };
        let Some((app, said)) = found else {
            return gone("Google Play knows no such subscription in this game".to_owned());
        };
        let mut now = match Now::read(&said, &product, &account) {
            Ok(now) => now,
            Err(why) => return gone(why),
        };
        let mut stands = now.stands()?;
        let is_had = matches!(stands, Stands::Active | Stands::Cancelled);
        if is_had && !now.is_acknowledged {
            match what {
                // It is written down first, and then acknowledged.
                Tend::Look => stands = Stands::Agreed,
                // The user is no more: Google gives the money back.
                Tend::Cancel if record.is_orphan => {}
                Tend::Begin | Tend::Cancel => {
                    let path =
                        format!("purchases/subscriptions/{product}/tokens/{token}:acknowledge");
                    let reply = self.asked(Method::Post, &app, &path, Some(&json!({})))?;
                    if !matches!(reply.status, 200 | 204) {
                        return Err(self.why(&reply, &app));
                    }
                }
            }
        }
        if what == Tend::Cancel && matches!(stands, Stands::Active | Stands::Suspended) {
            // For good: Google then offers no one to take it back behind the game's back.
            let body = json!({ "cancellationContext": {
                "cancellationType": "DEVELOPER_REQUESTED_STOP_PAYMENTS",
            } });
            let reply = self.asked(Method::Post, &app, &format!("{path}:cancel"), Some(&body))?;
            if matches!(reply.status, 200 | 204) {
                stands = Stands::Cancelled;
            } else {
                // Refused, it may be as it should be already.
                let why = self.why(&reply, &app);
                let reply = self.asked(Method::Get, &app, &path, None)?;
                if reply.status != 200 {
                    return Err(self.why(&reply, &app));
                }
                now = Now::read(
                    &crate::google_play::service::said(&reply),
                    &product,
                    &account,
                )?;
                stands = now.stands()?;
                if matches!(stands, Stands::Active | Stands::Suspended) {
                    return Err(why);
                }
            }
        }
        let payments = match stands {
            Stands::Waiting | Stands::Agreed => Vec::new(),
            _ => self.payments(&app, &now, record, stands, now_ms)?,
        };
        // Where it was taken back, or rests, Google may say a time that is to come.
        let until = now.until_ms.unwrap_or(now_ms);
        let until = match stands {
            Stands::Active => until,
            Stands::Cancelled if is_had => until,
            _ => until.min(now_ms),
        };
        Ok(Tended::Told(Told {
            stands,
            next_ms: (stands == Stands::Active && !now.has_failed()).then_some(until),
            until_ms: Some(until),
            failed: now.has_failed(),
            is_test: now.is_test,
            payments,
            proof: None,
        }))
    }

    fn asked(
        &mut self,
        method: Method,
        app: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Reply, String> {
        let google = self.google.as_mut().map_err(|fault| fault.why.clone())?;
        let reply = google.call(method, app, path, body);
        reply.map_err(|fault| fault.why)
    }

    fn why(&self, reply: &Reply, app: &str) -> String {
        match &self.google {
            Ok(google) => google.fault(reply, app, Of::Purchases).why,
            Err(fault) => fault.why.clone(),
        }
    }

    /// What was paid: the last payment, and how those stand now that are known. What was paid
    /// while nobody asked for more than a month is not among them, as Google names only the last.
    fn payments(
        &mut self,
        app: &str,
        now: &Now,
        record: &Subscription,
        stands: Stands,
        now_ms: u64,
    ) -> Result<Vec<Taken>, String> {
        let is_plain = |name: &&str| {
            let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-.".contains(&byte);
            name.starts_with(ORDER) && name.bytes().all(plain)
        };
        let last = Some(now.order.as_str()).filter(is_plain);
        let known = record.payments.iter();
        let known = known.filter(|one| one.from_ms + BACK_MS > now_ms);
        let known = known.map(|one| one.receipt.as_str()).filter(is_plain);
        let known = known.filter(|one| Some(*one) != last);
        let all: Vec<_> = last.into_iter().chain(known).collect();
        // All of them fail if Google does not know one.
        for names in [&all[..], &all[..all.len().min(1)]] {
            if names.is_empty() {
                break;
            }
            let names: Vec<_> = names.iter().map(|one| format!("orderIds={one}")).collect();
            let path = format!("orders:batchGet?{}", names.join("&"));
            let reply = self.asked(Method::Get, app, &path, None)?;
            match reply.status {
                200 => {
                    let said = said(&reply);
                    let orders = said["orders"].as_array().into_iter().flatten();
                    let orders = orders.filter_map(|one| paid(one, now.is_test));
                    return Ok(orders.collect());
                }
                400 | 404 => {}
                _ => return Err(self.why(&reply, app)),
            }
        }
        // One that is over may never have been paid, or its money given back.
        if stands == Stands::Over {
            return Ok(Vec::new());
        }
        // Google says that it is paid, and not how: as of a test, or for nothing.
        let started = now.started_ms.unwrap_or(record.made_ms);
        let receipt = match last {
            Some(name) => name.to_owned(),
            None => format!("Google Play {started}"),
        };
        let known = record.payments.iter().find(|one| one.receipt == receipt);
        let at_ms = match known {
            Some(known) => known.from_ms,
            None => record.lasts_ms.unwrap_or(started).max(started),
        };
        Ok(vec![Taken {
            receipt,
            at_ms,
            amount: None,
            went: Went::Paid,
        }])
    }
}

/// Reads an `Order`; `None` for one that is on its way.
fn paid(order: &Value, is_test: bool) -> Option<Taken> {
    let time = |of: &Value| of.as_str().and_then(read_time);
    let went = match order["state"].as_str()? {
        "PROCESSED" | "PENDING_REFUND" | "PARTIALLY_REFUNDED" => Went::Paid,
        "REFUNDED" => Went::Refunded,
        "CANCELED" => Went::Failed,
        _ => return None,
    };
    let month = &order["lineItems"][0]["subscriptionDetails"]["servicePeriodStartTime"];
    Some(Taken {
        receipt: order["orderId"].as_str()?.to_owned(),
        at_ms: time(month).or_else(|| time(&order["createTime"]))?,
        // What nobody paid is no income.
        amount: money(&order["total"]).filter(|_| !is_test),
        went,
    })
}

/// An amount as Google has one; `None` in a currency that is not known here.
fn money(amount: &Value) -> Option<Money> {
    let units = amount["units"].as_str().unwrap_or("0");
    let nanos = amount["nanos"].as_u64().unwrap_or(0);
    let text = format!("{units}.{nanos:09}");
    Money::parse(&text, amount["currencyCode"].as_str()?)
}
