//! The purchases of a hosted game, which its server asks Google about and consumes. Its
//! subscriptions are in [`subscriptions`](super::subscriptions).

use placewright_roles::{
    Begun, Bill, Looked, Order, OrderId, Subscription, SubscriptionId, Tend, Tended,
};
use serde_json::Value;

use super::service::{is_no_app, said, Google, Of};
use super::{alone, apps, begin, too_many, Tags, SERVICE_ACCOUNT};
use crate::asks::{Asks, Method};
use crate::{Fault, Settings, Teller};

pub(super) struct Hosted {
    pub(super) apps: Vec<String>,
    pub(super) google: Result<Google<Box<dyn Asks>>, Fault>,
}

impl Hosted {
    pub fn new(settings: &Settings, asks: Box<dyn Asks>) -> Hosted {
        let key = settings.get(SERVICE_ACCOUNT).map_or("", String::as_str);
        Hosted {
            apps: apps(settings),
            google: Google::new(key, asks),
        }
    }

    /// How a purchase stands, and consumes it if it is this order's and paid. `Err` is an
    /// answer too.
    fn stands(&mut self, id: &OrderId, order: &Order) -> Result<Looked, Looked> {
        let unknown = |fault: Fault| Looked::Unknown(fault.why);
        let google = (self.google.as_mut()).map_err(|fault| unknown(fault.clone()))?;
        let handed = order.token.as_deref().unwrap_or_default();
        let token = alone::token_of(handed)
            .ok_or_else(|| Looked::NotIts("it is no token of Google Play's".to_owned()))?;
        for app in &self.apps {
            let path = format!("purchases/productsv2/tokens/{token}");
            let reply = google
                .call(Method::Get, app, &path, None)
                .map_err(unknown)?;
            match reply.status {
                200 => {}
                // The app's id is wrong, and not the token.
                404 if is_no_app(&reply) => {
                    return Err(unknown(google.fault(&reply, app, Of::Purchases)))
                }
                // Not of this app; or of none, or too old for Google to know.
                400 | 404 | 410 => continue,
                _ => return Err(unknown(google.fault(&reply, app, Of::Purchases))),
            }
            let bought = Bought::read(&said(&reply), id, order)?;
            if !bought.is_consumed {
                let product = &bought.product;
                let path = format!("purchases/products/{product}/tokens/{token}:consume");
                let reply = google
                    .call(Method::Post, app, &path, None)
                    .map_err(unknown)?;
                // Whatever else it says, how the purchase stands is read again next time.
                if !matches!(reply.status, 200 | 204) {
                    return Err(unknown(google.fault(&reply, app, Of::Purchases)));
                }
            }
            return Ok(Looked::Paid {
                amount: None,
                receipt: bought.receipt,
                is_test: bought.is_test,
            });
        }
        Err(Looked::NotIts(
            "Google Play knows no such purchase in this game".to_owned(),
        ))
    }
}

/// A purchase that is of the order asked after, and paid.
struct Bought {
    product: String,
    /// Finished before: for this order, as its tags say so.
    is_consumed: bool,
    is_test: bool,
    receipt: String,
}

impl Bought {
    /// Reads a `ProductPurchaseV2`. `Err` is how the order stands otherwise.
    fn read(said: &Value, id: &OrderId, order: &Order) -> Result<Bought, Looked> {
        let text = |name: &str| said[name].as_str().unwrap_or_default();
        let items = said["productLineItem"].as_array().map_or(&[][..], |a| a);
        let [item] = items else {
            return Err(Looked::NotIts(
                "the purchase is not of one product".to_owned(),
            ));
        };
        let tags = Tags {
            product: item["productId"].as_str().unwrap_or_default(),
            account: text("obfuscatedExternalAccountId"),
            order: text("obfuscatedExternalProfileId"),
        };
        tags.are_of(id, order.begun.as_deref().unwrap_or_default())
            .map_err(Looked::NotIts)?;
        let state = said["purchaseStateContext"]["purchaseState"].as_str();
        match state.unwrap_or_default() {
            "PURCHASED" => {}
            "PENDING" => return Err(Looked::Coming),
            "CANCELLED" => {
                let why = "Google Play says the purchase was cancelled or refunded";
                return Err(Looked::Over(why.to_owned()));
            }
            other => {
                let why = format!("Google Play says the purchase is `{other}`");
                return Err(Looked::Unknown(why));
            }
        }
        let offer = &item["productOfferDetails"];
        let quantity = offer["quantity"].as_u64().unwrap_or(1);
        if quantity > 1 {
            return Err(Looked::Over(too_many(quantity)));
        }
        let receipt = match text("orderId") {
            // Google gives none for what was had for nothing.
            "" => "Google Play".to_owned(),
            order => order.to_owned(),
        };
        Ok(Bought {
            product: tags.product.to_owned(),
            is_consumed: offer["consumptionState"] == "CONSUMPTION_STATE_CONSUMED",
            is_test: said["testPurchaseContext"].is_object(),
            receipt,
        })
    }
}

impl Teller for Hosted {
    fn begin(&mut self, bill: &Bill) -> Result<Begun, String> {
        // A player is not sent to pay for what could not be asked after.
        if let Err(fault) = &self.google {
            return Err(fault.why.clone());
        }
        begin(bill)
    }

    fn look(&mut self, id: &OrderId, order: &Order) -> Looked {
        self.stands(id, order).unwrap_or_else(|stands| stands)
    }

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
}
