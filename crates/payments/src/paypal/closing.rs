//! Cancelling what the players of a game played alone are charged each month, for a developer
//! who closes it. Its records are in the players' saves, so PayPal's own lists are gone by: of
//! the products the game's relay made, which have ids of their own, their plans, and the plans'
//! subscriptions. The relay itself offers nothing of it.

use serde_json::{json, Value};

use super::subscriptions::{said, PAGE, PLANS, PRODUCTS, SUBSCRIPTIONS};
use super::{is_good, text, wrong, AtWork};
use crate::asks::{is_plain, Asks};
use crate::provider::{Closer, Renewed};

/// How many plans are asked about at once: their ids go in the address.
const PLANS_AT_ONCE: usize = 20;

/// Of each list, more pages than any game has. What is beyond is found once the command is
/// given again.
const MOST_PAGES: usize = 500;

impl<A: Asks> AtWork<A> {
    /// A whole list of PayPal's.
    fn all(&mut self, path: &str, list: &str) -> Result<Vec<Value>, String> {
        let mut all = Vec::new();
        for page in 1..=MOST_PAGES {
            let reply = self.call(&format!("{path}page_size={PAGE}&page={page}"), None)?;
            if !is_good(&reply) {
                return Err(wrong(&reply));
            }
            let mut said = said(&reply);
            let each = said[list].as_array_mut().map(std::mem::take);
            let each = each.unwrap_or_default();
            let is_last = each.len() < PAGE;
            all.extend(each);
            if is_last {
                break;
            }
        }
        Ok(all)
    }
}

/// The number of the subscription whose product has this id, in the relay's words for it.
fn item_of(id: &str, game: u64) -> Option<i64> {
    let number = id.strip_prefix(&format!("PW-ALONE-{game}-"))?;
    number.parse().ok()
}

impl<A: Asks> Closer for AtWork<A> {
    fn renewed(&mut self, game: u64) -> Result<Vec<Renewed>, String> {
        let products = self.all(&format!("{PRODUCTS}?"), "products")?;
        let mut renewed: Vec<Renewed> = Vec::new();
        for product in products {
            let id = text(&product, "/id");
            let Some(item) = item_of(id, game) else {
                continue;
            };
            let plans = self.all(&format!("{PLANS}?product_id={id}&"), "plans")?;
            let plans: Vec<_> = plans.iter().map(|plan| text(plan, "/id")).collect();
            if !plans.iter().all(|plan| is_plain(plan)) {
                return Err("PayPal gave a plan no id".to_owned());
            }
            for some in plans.chunks(PLANS_AT_ONCE) {
                let some = some.join(",");
                let path = format!("{SUBSCRIPTIONS}?plan_ids={some}&statuses=ACTIVE,SUSPENDED&");
                for one in self.all(&path, "subscriptions")? {
                    let name = text(&one, "/id").to_owned();
                    if !is_plain(&name) {
                        return Err("PayPal gave a subscription no id".to_owned());
                    }
                    if !renewed.iter().any(|known| known.name == name) {
                        renewed.push(Renewed { item, name });
                    }
                }
            }
        }
        Ok(renewed)
    }

    fn cancel(&mut self, game: u64, one: &Renewed) -> Result<(), String> {
        let path = format!("{SUBSCRIPTIONS}/{}", one.name);
        let reply = self.call(&path, None)?;
        if !is_good(&reply) {
            return Err(wrong(&reply));
        }
        let now = said(&reply);
        let ours = format!("relay/subscription/{}/{game}/", one.item);
        if !text(&now, "/custom_id").starts_with(&ours) {
            return Err("PayPal says it is of something else".to_owned());
        }
        if !matches!(text(&now, "/status"), "ACTIVE" | "SUSPENDED") {
            return Ok(());
        }
        let body = json!({ "reason": "The developer ended the game's subscriptions." });
        let once = format!("close-{}", one.name);
        let reply = self.call(&format!("{path}/cancel"), Some((&body, once)))?;
        if is_good(&reply) {
            return Ok(());
        }
        // Refused, its player may have cancelled it at this moment.
        let again = self.call(&path, None)?;
        let is_over = matches!(text(&said(&again), "/status"), "CANCELLED" | "EXPIRED");
        match is_good(&again) && is_over {
            true => Ok(()),
            false => Err(wrong(&reply)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::PayPal;
    use super::*;
    use crate::stand_in::{settings, StandIn};
    use crate::Provider;

    /// Makes one as the relay does, or as somebody else, and gives PayPal's name for it.
    fn begun(paypal: &StandIn, product: &str, custom_id: &str, unique: &str) -> String {
        let mut work = AtWork::new(&settings(), paypal.clone());
        let body = json!({ "id": product, "name": "Club", "description": "-" });
        let mut post = |path: &str, body: Value, once: String| {
            let reply = work.call(path, Some((&body, once))).unwrap();
            assert!(is_good(&reply), "{}", wrong(&reply));
            text(&said(&reply), "/id").to_owned()
        };
        let product = post(PRODUCTS, body, format!("product-{product}"));
        let price = json!({ "currency_code": "USD", "value": "4.99" });
        let cycle = json!({ "pricing_scheme": { "fixed_price": price } });
        let body = json!({
            "product_id": product, "status": "ACTIVE", "billing_cycles": [cycle],
        });
        let plan = post(PLANS, body, format!("plan-{product}"));
        let back = "https://www.paypal.com/";
        let context = json!({ "user_action": "CONTINUE", "return_url": back, "cancel_url": back });
        let body =
            json!({ "plan_id": plan, "custom_id": custom_id, "application_context": context });
        let name = post(SUBSCRIPTIONS, body, unique.to_owned());
        paypal.agree(&name);
        let path = format!("{SUBSCRIPTIONS}/{name}/activate");
        let reply = work.call(&path, Some((&json!({}), format!("a-{unique}"))));
        assert!(is_good(&reply.unwrap()));
        name
    }

    fn closer(paypal: &StandIn) -> Box<dyn Closer> {
        PayPal
            .closer(&settings(), Box::new(paypal.clone()))
            .unwrap()
    }

    fn stands(paypal: &StandIn, name: &str) -> &'static str {
        let all = paypal.subscriptions();
        all.into_iter().find(|(one, _)| one == name).unwrap().1
    }

    #[test]
    fn all_of_one_game_are_found_and_cancelled_and_no_others() {
        let paypal = StandIn::default();
        let mut ours = Vec::new();
        // More than a page of them, of two things the game sells.
        for count in 0..45 {
            let item = 7 + count % 2;
            let custom_id = format!("relay/subscription/{item}/9/42/{count:032x}");
            let product = format!("PW-ALONE-9-{item}");
            ours.push(begun(&paypal, &product, &custom_id, &format!("u{count}")));
        }
        let others = [
            begun(
                &paypal,
                "PW-ALONE-99-7",
                "relay/subscription/7/99/1/ab",
                "x1",
            ),
            begun(&paypal, "PROD-HOSTED", "9/42/ab", "x2"),
        ];
        // One that somebody made by hand of the game's own product.
        let odd = begun(&paypal, "PW-ALONE-9-7", "by hand", "x3");
        paypal.cancel_there(&ours[0]);

        let mut closer = closer(&paypal);
        let found = closer.renewed(9).unwrap();
        assert_eq!(found.len(), 45, "44 of the game's players, and the odd one");
        let mut left = Vec::new();
        for one in &found {
            left.extend(
                closer
                    .cancel(9, one)
                    .err()
                    .map(|why| (one.name.clone(), why)),
            );
        }
        assert_eq!(left.len(), 1, "{left:?}");
        assert_eq!(left[0].0, odd);
        assert!(ours.iter().all(|one| stands(&paypal, one) == "CANCELLED"));
        assert!(others.iter().all(|one| stands(&paypal, one) == "ACTIVE"));
        assert_eq!(closer.renewed(9).unwrap().len(), 1);
        assert!(closer.renewed(8).unwrap().is_empty());
        // Cancelled already is cancelled.
        assert_eq!(closer.cancel(9, &found[0]), Ok(()));
    }

    #[test]
    fn what_paypal_does_not_answer_is_said_and_not_taken_for_none() {
        let paypal = StandIn::default();
        let custom_id = "relay/subscription/7/9/42/ab";
        let name = begun(&paypal, "PW-ALONE-9-7", custom_id, "u1");
        let mut closer = closer(&paypal);
        let found = closer.renewed(9).unwrap();
        paypal.lose_next("/cancel");
        assert!(closer.cancel(9, &found[0]).is_err());
        assert_eq!(stands(&paypal, &name), "CANCELLED", "its answer was lost");
        assert_eq!(closer.cancel(9, &found[0]), Ok(()));
        paypal.break_down(true);
        assert!(closer.renewed(9).is_err());
    }
}
