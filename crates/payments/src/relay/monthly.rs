//! What a game played alone does for subscriptions: it asks its relay, and believes the receipt
//! the relay signs, which says how one stands and the day to which it is paid.
//!
//! A receipt is for one subscription of one save: it names the game, the player, the order, which
//! has a part that only the save holds, and the provider's own name for it. One that is asked
//! for also names the question, so that one from before is no answer. The last is kept with the
//! record, and is what the record is believed by with no network.

use ed25519_dalek::VerifyingKey;
use placewright_roles::{
    read_time, Begun, Bill, Goods, Money, Proof, Stands, Subscription, SubscriptionId, Taken, Tend,
    Tended, Told, Went, RELAY,
};
use serde_json::{json, Value};

use super::{item_name, receipt, AtWork, NOTHING_THERE};
use crate::asks::is_plain;
use crate::till::unique;

/// What is signed begins so, as `relay.mjs` has it.
pub(super) const SIGNED: &str = "placewright-subscription-1.";

/// Comes before the plan in the terms of a subscription that moves no real money.
const TRIED: &str = "sandbox ";

/// Said of a relay that answers and has no such routes.
const OLD: &str = "the game's relay is from before subscriptions: its developer has to deploy it \
                   again, in the wizard's Purchases step";

/// What a receipt says, if it is the relay's own and is for this subscription of this save.
fn signed(
    key: &VerifyingKey,
    receipt: &str,
    id: &SubscriptionId,
    record: &Subscription,
) -> Option<Value> {
    let said = receipt::said(key, SIGNED, receipt)?;
    let is = |name: &str, what: &str| said[name].as_str() == Some(what);
    let order = format!("{}/{}/{}", id.game.0, id.user, record.unique);
    let ours = is("game", &id.game.0.to_string())
        && is("player", &id.user.to_string())
        && is("order", &order)
        && is("item", &item_name(Goods::Subscription, id.item))
        && is("payment", record.begun.as_deref()?);
    ours.then_some(said)
}

fn time(said: &Value, name: &str) -> Option<u64> {
    said[name].as_str().and_then(read_time)
}

/// The record with what its last receipt does not bear out taken away.
pub(super) fn believed(
    key: &VerifyingKey,
    id: &SubscriptionId,
    mut record: Subscription,
) -> Subscription {
    if record.through != RELAY {
        return record;
    }
    let receipt = record.token.as_deref().unwrap_or_default();
    let said = signed(key, receipt, id, &record);
    if let Some(at) = said.as_ref().and_then(|said| time(said, "said")) {
        record.seen_ms = record.seen_ms.max(at);
    }
    record.believe(said.map(|said| time(&said, "until").unwrap_or(0)));
    record
}

/// What a receipt tells of a subscription.
fn told(said: &Value, receipt: &str, record: &Subscription) -> Option<Told> {
    let text = |of: &Value, name: &str| of[name].as_str().unwrap_or_default().to_owned();
    let taken = |one: &Value| {
        let amount = Money::parse(&text(one, "amount"), &text(one, "currency"))?;
        let is_all = record.amount.is_none_or(|owed| {
            record.was_paid || (owed.currency() == amount.currency() && amount.parts >= owed.parts)
        });
        Some(Taken {
            receipt: Some(text(one, "id")).filter(|id| is_plain(id))?,
            at_ms: time(one, "time")?,
            amount: Some(amount),
            went: match &*text(one, "went") {
                "paid" if is_all => Went::Paid,
                "refunded" => Went::Refunded,
                "paid" | "failed" => Went::Failed,
                _ => return None,
            },
        })
    };
    Some(Told {
        stands: match &*text(said, "state") {
            "waiting" => Stands::Waiting,
            "agreed" => Stands::Agreed,
            "active" => Stands::Active,
            "suspended" => Stands::Suspended,
            "cancelled" => Stands::Cancelled,
            "over" => Stands::Over,
            _ => return None,
        },
        next_ms: time(said, "next"),
        until_ms: None,
        failed: said["failed"].as_bool()?,
        is_test: said["test"].as_bool()?,
        payments: said["payments"]
            .as_array()?
            .iter()
            .map(taken)
            .collect::<Option<_>>()?,
        proof: Some(Proof {
            receipt: receipt.to_owned(),
            said_ms: time(said, "said")?,
        }),
    })
}

impl AtWork {
    pub(super) fn subscribe(&self, bill: &Bill) -> Result<Begun, String> {
        let (status, said) = self.ask("/subscriptions", &self.wants(bill))?;
        if (status, said["error"].as_str()) == (404, Some(NOTHING_THERE)) {
            return Ok(Begun::Closed(OLD.to_owned()));
        }
        let said = self.good(status, said)?;
        self.same_price(&said, bill)?;
        let text = |name: &str| said[name].as_str().unwrap_or_default();
        let (payment, page, plan) = (text("payment"), text("page"), text("plan"));
        if !is_plain(payment) || !is_plain(plan) || !page.starts_with("https://") {
            return Err("the relay gave no page to agree on".to_owned());
        }
        let before = match said["test"].as_bool() {
            Some(true) => TRIED,
            _ => "",
        };
        Ok(Begun::Terms {
            address: page.to_owned(),
            payment: payment.to_owned(),
            terms: format!("{before}{plan}"),
        })
    }

    pub(super) fn tended(
        &self,
        id: &SubscriptionId,
        record: &Subscription,
        what: Tend,
    ) -> Result<Tended, String> {
        let name = record.begun.as_deref().unwrap_or_default();
        if !is_plain(name) {
            return Ok(Tended::Gone(
                "the relay names no subscription so".to_owned(),
            ));
        }
        let once = unique();
        let wants = json!({
            "order": format!("{}/{}/{}", id.game.0, id.user, record.unique),
            "item": item_name(Goods::Subscription, id.item),
            "payment": name,
            "once": once,
        });
        let route = match what {
            Tend::Look => "/subscriptions/look",
            Tend::Begin => "/subscriptions/activate",
            Tend::Cancel => "/subscriptions/cancel",
        };
        let (status, said) = self.ask(route, &wants)?;
        if (status, said["error"].as_str()) == (404, Some(NOTHING_THERE)) {
            return Err(OLD.to_owned());
        }
        let said = self.good(status, said)?;
        if said["state"] == "gone" {
            let why = said["why"].as_str().unwrap_or("the relay knows none such");
            // One that was paid may be of another account of the developer's, and its player may
            // still be charged for it, unless nobody ever was.
            let terms = record.terms.as_deref().unwrap_or_default();
            return match record.was_paid && !terms.starts_with(TRIED) {
                true => Err(why.to_owned()),
                false => Ok(Tended::Gone(why.to_owned())),
            };
        }
        let receipt = said["receipt"].as_str().unwrap_or_default();
        let said = signed(&self.key, receipt, id, record);
        let said = said.filter(|said| said["once"] == once.as_str());
        let told = said.and_then(|said| told(&said, receipt, record));
        // A bad one ends nothing: the player may have paid.
        told.map(Tended::Told)
            .ok_or_else(|| "the receipt is not the relay's for this subscription".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use placewright_roles::{GameId, Standing};

    use super::*;

    /// The receipt `relay/tests/subscriptions.test.mjs` has the relay sign.
    const KNOWN: &str = include_str!("../../relay/tests/monthly.json");
    const KEY: &str = include_str!("../../relay/tests/receipt.json");

    fn at(text: &str) -> u64 {
        read_time(&format!("{text}T10:00:00Z")).unwrap()
    }

    fn record() -> (SubscriptionId, Subscription) {
        let id = SubscriptionId {
            game: GameId(9),
            user: 1,
            item: 7,
        };
        let record = Subscription {
            unique: "ab".repeat(16),
            name: "Gold club".to_owned(),
            through: RELAY.to_owned(),
            robux: 0,
            amount: Money::new(499, "USD"),
            place: 1,
            made_ms: at("2027-01-31"),
            begun: Some("I-1".to_owned()),
            terms: Some("P-1".to_owned()),
            token: None,
            standing: Standing::Agreed,
            to_cancel: false,
            is_orphan: false,
            failed: false,
            was_paid: false,
            next_ms: None,
            lasts_ms: None,
            heard_ms: 0,
            seen_ms: 0,
            payments: Vec::new(),
        };
        (id, record)
    }

    fn known() -> (VerifyingKey, String) {
        let [known, keys] = [KNOWN, KEY].map(|text| serde_json::from_str::<Value>(text).unwrap());
        let key = receipt::read_key(keys["jwk"]["x"].as_str().unwrap()).unwrap();
        (key, known["receipt"].as_str().unwrap().to_owned())
    }

    /// The record as it is once the known receipt was heard.
    fn heard() -> (VerifyingKey, SubscriptionId, Subscription) {
        let ((key, receipt), (id, mut record)) = (known(), record());
        let said = signed(&key, &receipt, &id, &record).unwrap();
        record.hear(&told(&said, &receipt, &record).unwrap(), at("2027-02-10"));
        (key, id, record)
    }

    #[test]
    fn the_relays_receipt_says_until_when_it_is_paid() {
        let (key, id, record) = heard();
        assert_eq!(record.standing, Standing::Active);
        assert_eq!(record.paid_until_ms(), Some(at("2027-02-28")));
        assert_eq!(record.seen_ms, at("2027-02-10"));
        // Read again with no network, it is as it was.
        assert_eq!(believed(&key, &id, record.clone()), record);
        assert!(record.is_subscribed(at("2027-02-27")));
        assert!(!record.is_subscribed(at("2027-02-28")));
    }

    #[test]
    fn a_save_that_was_changed_has_no_more_than_its_receipt_says() {
        let (key, id, good) = heard();
        // Longer than it is paid, by hand.
        let mut long = good.clone();
        long.payments[0].until_ms = at("2037-01-01");
        let long = believed(&key, &id, long);
        assert_eq!(long.paid_until_ms(), Some(at("2027-02-28")));
        // The receipt of one save beside the record of another, and one that was changed, is none.
        let (other, _) = receipt::make_key().unwrap();
        let other = receipt::read_key(&other).unwrap();
        let none = |key: &VerifyingKey, id: &SubscriptionId, change: fn(&mut Subscription)| {
            let mut record = good.clone();
            change(&mut record);
            let record = believed(key, id, record);
            assert!(!record.is_subscribed(at("2027-02-11")), "{record:?}");
            assert_eq!(record.heard_ms, 0, "the relay is asked anew");
        };
        none(&other, &id, |_| {});
        none(&key, &id, |one| one.unique = "cd".repeat(16));
        none(&key, &id, |one| one.begun = Some("I-2".to_owned()));
        none(&key, &id, |one| one.token = None);
        none(&key, &id, |one| {
            one.token = one.token.take().map(|token| token.replace('.', "A."));
        });
        for theirs in [
            SubscriptionId {
                user: 2,
                ..id.clone()
            },
            SubscriptionId {
                item: 8,
                ..id.clone()
            },
            SubscriptionId {
                game: GameId(8),
                ..id.clone()
            },
        ] {
            none(&key, &theirs, |_| {});
        }
        // One of somebody else's provider is not gone by here.
        let mut hosted = good.clone();
        (hosted.through, hosted.token) = ("paypal".to_owned(), None);
        assert_eq!(believed(&key, &id, hosted.clone()), hosted);
    }
}
