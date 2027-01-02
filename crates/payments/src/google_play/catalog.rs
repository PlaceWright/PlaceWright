//! Puts what a game sells in Google Play, where each thing has to be before it can be sold
//! there: made with a starting price for every country, and afterwards kept to the project's
//! names and descriptions. A price that is there is the developer's, and is changed only when
//! they ask for that.
//!
//! A subscription has one base plan, which renews each month.
//!
//! <https://developers.google.com/android-publisher/api-ref/rest/v3/monetization.onetimeproducts>,
//! <https://developers.google.com/android-publisher/api-ref/rest/v3/monetization.subscriptions>

use std::collections::BTreeMap;

use placewright_roles::{Goods, Money};
use serde_json::{json, Value};

use super::service::{message, said, Google, Of};
use super::{apps, GooglePlay, PLAN};
use crate::asks::{Asks, Method, Reply};
use crate::hosts::Job;
use crate::{Fault, Item, Provider, Sales, Settings};

/// The language of the names and descriptions unless another is given.
pub const LANGUAGE: &str = "en-US";

/// The way each product is sold. A developer may add others to it in Play Console.
const OPTION: &str = "buy";

/// What Google takes of a name and a description, in characters.
const MOST_TITLE: usize = 55;
const MOST_DESCRIPTION: usize = 200;

/// Products on a page of the list. An answer has to stay short enough to be read.
const PAGE: usize = 100;

/// What becomes of the price of what is in Google Play already.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prices {
    /// It stays as it is there.
    Keep,
    /// It is worked out from the project again, for every country: only when the developer asks.
    Reset,
}

/// What came of sending the list, each by its id in Google Play.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sent {
    pub made: Vec<String>,
    /// Those that were there and had something changed.
    pub changed: Vec<String>,
    /// Those that were there as they should be.
    pub same: Vec<String>,
    /// Those of them the developer has turned off in Play Console, which are left so.
    pub off: Vec<String>,
    /// Those Google would not take, each with why. The others are sent all the same.
    pub refused: Vec<(String, Fault)>,
}

fn stopped() -> Fault {
    Fault::new(
        "Stopped",
        "Stopped. Some products may not be in Google Play yet: send them again to go on.",
    )
}

/// Sends everything that has a price to each of the game's apps. What is there and is not on
/// the list is left alone. Done again, it goes on where it was stopped.
pub fn send(
    key: &str,
    settings: &Settings,
    sales: &Sales,
    language: &str,
    prices: Prices,
    job: &Job<'_>,
) -> Result<Sent, Fault> {
    let mut sender = Sender {
        google: Google::new(key, job.asks)?,
        app: String::new(),
        language,
        prices,
        worked_out: BTreeMap::new(),
        sent: Sent::default(),
    };
    let goods = [
        (Goods::Product, &sales.products),
        (Goods::Pass, &sales.passes),
        (Goods::Subscription, &sales.subscriptions),
    ];
    let all = goods
        .into_iter()
        .flat_map(|(goods, items)| items.iter().map(move |item| (goods, item)));
    let all: Vec<_> = all
        .filter_map(|(goods, item)| Some((goods, item, item.price(sales)?)))
        .collect();
    let apps = apps(settings);
    let has_monthly = all.iter().any(|(goods, ..)| *goods == Goods::Subscription);
    let steps = (apps.len() * (all.len() + 1)) as f32;
    let mut done = 0.0;
    let mut say = |what: &str| {
        if job.is_stopped() {
            return Err(stopped());
        }
        (job.say)(what, done / steps);
        done += 1.0;
        Ok(())
    };
    for app in apps {
        say(&format!("Reading what is in Google Play for {app}"))?;
        sender.app = app;
        let there = sender.list(job)?;
        let monthly = match has_monthly {
            true => sender.list_monthly(job)?,
            false => BTreeMap::new(),
        };
        for (goods, item, price) in &all {
            let id = i64::try_from(item.id).ok();
            let Some(id) = id.and_then(|id| GooglePlay.product(*goods, id)) else {
                continue;
            };
            let listing = listing(item, language);
            let title = listing["title"].as_str().unwrap_or_default();
            say(&format!("Sending {title}"))?;
            let put = match goods {
                Goods::Subscription => sender.put_monthly(&id, listing, *price, monthly.get(&id)),
                _ => sender.put(&id, listing, *price, there.get(&id)),
            };
            match put {
                Ok(()) => {}
                // Of this one alone. Anything else would be so of the next as well.
                Err(Wrong::Item(fault)) => sender.sent.refused.push((id, fault)),
                Err(Wrong::All(fault)) => return Err(fault),
            }
        }
    }
    Ok(sender.sent)
}

/// What a player reads of an item in Google Play. Google wants both texts.
fn listing(item: &Item, language: &str) -> Value {
    let cut = |text: &str, most: usize| text.trim().chars().take(most).collect::<String>();
    let title = match cut(&item.name, MOST_TITLE) {
        name if name.is_empty() => item.id.to_string(),
        name => name,
    };
    let description = match cut(&item.description, MOST_DESCRIPTION) {
        text if text.is_empty() => title.clone(),
        text => text,
    };
    json!({ "languageCode": language, "title": title, "description": description })
}

/// An amount as Google has one.
fn money(amount: Money) -> Value {
    let text = amount.amount();
    let (units, part) = text.split_once('.').unwrap_or((&text, ""));
    let nanos: u32 = format!("{part:0<9}").parse().unwrap_or(0);
    json!({ "currencyCode": amount.currency(), "units": units, "nanos": nanos })
}

enum Wrong {
    Item(Fault),
    All(Fault),
}

impl From<Fault> for Wrong {
    fn from(fault: Fault) -> Wrong {
        Wrong::All(fault)
    }
}

struct Sender<'a> {
    google: Google<&'a dyn Asks>,
    app: String,
    language: &'a str,
    prices: Prices,
    /// What Google worked out from each price, for every country.
    worked_out: BTreeMap<String, Value>,
    sent: Sent,
}

impl Sender<'_> {
    fn good(&self, reply: Reply) -> Result<Value, Wrong> {
        match reply.status {
            200 | 204 => Ok(said(&reply)),
            400 | 409 => Err(Wrong::Item(Fault::new(
                "Google Play refused it",
                format!("Google Play says: {}", message(&reply)),
            ))),
            _ => Err(Wrong::All(self.google.fault(
                &reply,
                &self.app,
                Of::Products,
            ))),
        }
    }

    fn ask(&mut self, method: Method, path: &str, body: Option<&Value>) -> Result<Value, Wrong> {
        let reply = self.google.call(method, &self.app, path, body)?;
        self.good(reply)
    }

    /// Every product of the app, by its id, with no prices: those of one are long.
    fn list(&mut self, job: &Job<'_>) -> Result<BTreeMap<String, Value>, Fault> {
        let fields = "productId,listings,regionsVersion,purchaseOptions(purchaseOptionId,state)";
        self.list_of(job, "oneTimeProducts", fields)
    }

    /// The same of its subscriptions.
    fn list_monthly(&mut self, job: &Job<'_>) -> Result<BTreeMap<String, Value>, Fault> {
        let fields = "productId,listings,basePlans(basePlanId,state)";
        self.list_of(job, "subscriptions", fields)
    }

    fn list_of(
        &mut self,
        job: &Job<'_>,
        what: &str,
        fields: &str,
    ) -> Result<BTreeMap<String, Value>, Fault> {
        let mut all = BTreeMap::new();
        let mut page = String::new();
        loop {
            if job.is_stopped() {
                return Err(stopped());
            }
            let path =
                format!("{what}?pageSize={PAGE}{page}&fields=nextPageToken,{what}({fields})");
            let said = match self.ask(Method::Get, &path, None) {
                Ok(said) => said,
                Err(Wrong::Item(fault) | Wrong::All(fault)) => return Err(fault),
            };
            for one in said[what].as_array().into_iter().flatten() {
                if let Some(id) = one["productId"].as_str() {
                    all.insert(id.to_owned(), one.clone());
                }
            }
            match said["nextPageToken"].as_str() {
                Some(next) if !next.is_empty() => page = format!("&pageToken={}", escaped(next)),
                _ => return Ok(all),
            }
        }
    }

    fn put(
        &mut self,
        id: &str,
        listing: Value,
        price: Money,
        there: Option<&Value>,
    ) -> Result<(), Wrong> {
        let Some(there) = there else {
            self.make(id, listing, price)?;
            self.turn_on(id)?;
            self.sent.made.push(id.to_owned());
            return Ok(());
        };
        let mut changed = self.rename(id, listing, there)?;
        let options = there["purchaseOptions"].as_array().into_iter().flatten();
        let mut options = options.filter(|one| one["purchaseOptionId"] == OPTION);
        let state = options.next().map(|one| one["state"].as_str());
        let state = state.map(Option::unwrap_or_default);
        if self.prices == Prices::Reset && state.is_some() {
            self.reprice(id, price)?;
            changed = true;
        }
        match state {
            // It was made, and the sending was stopped before it was turned on.
            Some("DRAFT") => {
                self.turn_on(id)?;
                changed = true;
            }
            Some("INACTIVE" | "INACTIVE_PUBLISHED") => self.sent.off.push(id.to_owned()),
            // One made in Play Console is sold as it is there.
            _ => {}
        }
        let list = match changed {
            true => &mut self.sent.changed,
            false => &mut self.sent.same,
        };
        list.push(id.to_owned());
        Ok(())
    }

    /// What a price comes to in every country, as Google works it out today: with the taxes
    /// that are in a price there, and in the country's own currency.
    fn work_out(&mut self, price: Money) -> Result<Value, Wrong> {
        let key = format!("{}{}", price.amount(), price.currency());
        if let Some(known) = self.worked_out.get(&key) {
            return Ok(known.clone());
        }
        let asked = json!({ "price": money(price) });
        let said = self.ask(Method::Post, "pricing:convertRegionPrices", Some(&asked))?;
        let regions = said["convertedRegionPrices"].as_object().into_iter();
        let regions: Vec<_> = regions
            .flatten()
            .map(|(code, one)| {
                json!({
                    "regionCode": code, "price": one["price"], "availability": "AVAILABLE",
                })
            })
            .collect();
        let others = &said["convertedOtherRegionsPrice"];
        let worked_out = json!({
            "version": said["regionVersion"]["version"],
            "regions": regions,
            "others": {
                "availability": "AVAILABLE",
                "usdPrice": others["usdPrice"], "eurPrice": others["eurPrice"],
            },
        });
        self.worked_out.insert(key, worked_out.clone());
        Ok(worked_out)
    }

    /// Writes some of a product. `version` is that of Google's list of countries which the
    /// prices are of.
    fn write(
        &mut self,
        id: &str,
        fields: &str,
        version: &Value,
        mut product: Value,
    ) -> Result<(), Wrong> {
        product["packageName"] = json!(self.app);
        product["productId"] = json!(id);
        let path = format!(
            "onetimeproducts/{id}?updateMask={fields}&allowMissing=true&\
             regionsVersion.version={}&fields=productId",
            escaped(version.as_str().unwrap_or_default())
        );
        self.ask(Method::Patch, &path, Some(&product)).map(drop)
    }

    fn make(&mut self, id: &str, listing: Value, price: Money) -> Result<(), Wrong> {
        let worked_out = self.work_out(price)?;
        let product = json!({
            "listings": [listing],
            "purchaseOptions": [{
                "purchaseOptionId": OPTION,
                // A game is told of one at a time.
                "buyOption": { "legacyCompatible": true, "multiQuantityEnabled": false },
                "regionalPricingAndAvailabilityConfigs": worked_out["regions"],
                "newRegionsConfig": worked_out["others"],
            }],
        });
        let fields = "listings,purchaseOptions";
        self.write(id, fields, &worked_out["version"], product)
    }

    /// A product that is made is not sold until the way it is sold is turned on.
    fn turn_on(&mut self, id: &str) -> Result<(), Wrong> {
        let asked = json!({ "requests": [{ "activatePurchaseOptionRequest": {
            "packageName": self.app, "productId": id, "purchaseOptionId": OPTION,
        } }] });
        let path = format!(
            "oneTimeProducts/{id}/purchaseOptions:batchUpdateStates?fields=oneTimeProducts(\
             productId)"
        );
        self.ask(Method::Post, &path, Some(&asked)).map(drop)
    }

    /// Writes the name and the description, if they are others than those there. What is there
    /// in another language stays.
    fn rename(&mut self, id: &str, listing: Value, there: &Value) -> Result<bool, Wrong> {
        let Some(listings) = renamed(listing, there, self.language) else {
            return Ok(false);
        };
        let version = &there["regionsVersion"]["version"];
        self.write(id, "listings", version, json!({ "listings": listings }))?;
        Ok(true)
    }

    /// Gives it the project's price anew. All else of how it is sold stays.
    fn reprice(&mut self, id: &str, price: Money) -> Result<(), Wrong> {
        let worked_out = self.work_out(price)?;
        let path = format!("oneTimeProducts/{id}?fields=purchaseOptions");
        let mut product = self.ask(Method::Get, &path, None)?;
        let options = product["purchaseOptions"].as_array_mut();
        for option in options.into_iter().flatten() {
            if option["purchaseOptionId"] != OPTION {
                continue;
            }
            let prices = &mut option["regionalPricingAndAvailabilityConfigs"];
            for new in worked_out["regions"].as_array().into_iter().flatten() {
                let old = prices.as_array_mut().into_iter().flatten();
                let mut old = old.filter(|one| one["regionCode"] == new["regionCode"]);
                // Where the developer does not sell it, it is still not sold.
                if let Some(old) = old.next() {
                    old["price"] = new["price"].clone();
                }
            }
            if let Some(others) = option["newRegionsConfig"].as_object_mut() {
                for name in ["usdPrice", "eurPrice"] {
                    others.insert(name.to_owned(), worked_out["others"][name].clone());
                }
            }
        }
        self.write(id, "purchaseOptions", &worked_out["version"], product)
    }
}

/// The names and descriptions of what is there, with this one in its language; `None` if it is
/// there as it is. What only Google Play has of it, as a subscription's benefits, stays.
fn renamed(listing: Value, there: &Value, language: &str) -> Option<Vec<Value>> {
    let mut listings = there["listings"].as_array().cloned().unwrap_or_default();
    let mut all = listings.iter_mut();
    match all.find(|one| one["languageCode"] == language) {
        Some(one) => {
            let fields = ["title", "description"];
            if fields.iter().all(|field| one[field] == listing[field]) {
                return None;
            }
            for field in fields {
                one[field] = listing[field].clone();
            }
        }
        None => listings.push(listing),
    }
    Some(listings)
}

/// A subscription: a base plan that is paid each month, and nothing else.
impl Sender<'_> {
    fn put_monthly(
        &mut self,
        id: &str,
        listing: Value,
        price: Money,
        there: Option<&Value>,
    ) -> Result<(), Wrong> {
        let worked_out = self.work_out(price)?;
        let version = &worked_out["version"];
        let Some(there) = there else {
            let body = json!({ "listings": [listing], "basePlans": [plan(&worked_out)] });
            self.write_monthly(id, "listings,basePlans", version, body)?;
            self.turn_on_monthly(id)?;
            self.sent.made.push(id.to_owned());
            return Ok(());
        };
        let mut changed = false;
        if let Some(listings) = renamed(listing, there, self.language) {
            let body = json!({ "listings": listings });
            self.write_monthly(id, "listings", version, body)?;
            changed = true;
        }
        let plans = there["basePlans"].as_array().into_iter().flatten();
        let mut plans = plans.filter(|one| one["basePlanId"] == PLAN);
        let state = plans.next().map(|one| one["state"].as_str());
        let state = state.map(Option::unwrap_or_default);
        if state.is_none() || self.prices == Prices::Reset {
            self.reprice_monthly(id, &worked_out)?;
            changed = true;
        }
        match state {
            // It was made, and the sending was stopped before it was turned on.
            None | Some("DRAFT") => {
                self.turn_on_monthly(id)?;
                changed = true;
            }
            Some("INACTIVE") => self.sent.off.push(id.to_owned()),
            _ => {}
        }
        let list = match changed {
            true => &mut self.sent.changed,
            false => &mut self.sent.same,
        };
        list.push(id.to_owned());
        Ok(())
    }

    fn write_monthly(
        &mut self,
        id: &str,
        fields: &str,
        version: &Value,
        mut subscription: Value,
    ) -> Result<(), Wrong> {
        subscription["packageName"] = json!(self.app);
        subscription["productId"] = json!(id);
        let path = format!(
            "subscriptions/{id}?updateMask={fields}&allowMissing=true&\
             regionsVersion.version={}&fields=productId",
            escaped(version.as_str().unwrap_or_default())
        );
        self.ask(Method::Patch, &path, Some(&subscription))
            .map(drop)
    }

    fn turn_on_monthly(&mut self, id: &str) -> Result<(), Wrong> {
        let path = format!("subscriptions/{id}/basePlans/{PLAN}:activate?fields=productId");
        self.ask(Method::Post, &path, Some(&json!({}))).map(drop)
    }

    /// Gives the base plan the project's price, or makes it. Google asks the new price of new
    /// subscribers alone: those there are go on at their own until they are moved by another
    /// method, which nothing here calls.
    fn reprice_monthly(&mut self, id: &str, worked_out: &Value) -> Result<(), Wrong> {
        let path = format!("subscriptions/{id}?fields=basePlans");
        let there = self.ask(Method::Get, &path, None)?;
        let mut plans = there["basePlans"].as_array().cloned().unwrap_or_default();
        match plans.iter_mut().find(|one| one["basePlanId"] == PLAN) {
            None => plans.push(plan(worked_out)),
            Some(plan) => {
                // Where the developer does not sell it, it is still not sold.
                for old in plan["regionalConfigs"].as_array_mut().into_iter().flatten() {
                    let new = worked_out["regions"].as_array().into_iter().flatten();
                    let mut new = new.filter(|one| one["regionCode"] == old["regionCode"]);
                    if let Some(new) = new.next() {
                        old["price"] = new["price"].clone();
                    }
                }
                if let Some(others) = plan["otherRegionsConfig"].as_object_mut() {
                    for name in ["usdPrice", "eurPrice"] {
                        others.insert(name.to_owned(), worked_out["others"][name].clone());
                    }
                }
            }
        }
        let body = json!({ "basePlans": plans });
        self.write_monthly(id, "basePlans", &worked_out["version"], body)
    }
}

/// The base plan, with what each country pays. How long a payment that failed is tried again is
/// left to Google: some days while the player has it, and then until 60 days are over.
fn plan(worked_out: &Value) -> Value {
    let regions = worked_out["regions"].as_array().into_iter().flatten();
    let regions = regions.map(|one| {
        json!({
            "regionCode": one["regionCode"],
            "price": one["price"],
            "newSubscriberAvailability": true,
        })
    });
    json!({
        "basePlanId": PLAN,
        "autoRenewingBasePlanType": {
            "billingPeriodDuration": "P1M",
            // Begun anew in Google Play, nobody would know which player it is for.
            "resubscribeState": "RESUBSCRIBE_STATE_INACTIVE",
        },
        "regionalConfigs": regions.collect::<Vec<_>>(),
        "otherRegionsConfig": {
            "usdPrice": worked_out["others"]["usdPrice"],
            "eurPrice": worked_out["others"]["eurPrice"],
            "newSubscriberAvailability": true,
        },
    })
}

/// A text as a value in an address.
fn escaped(text: &str) -> String {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte);
    let escape = |byte: u8| match plain(byte) {
        true => char::from(byte).to_string(),
        false => format!("%{byte:02X}"),
    };
    text.bytes().map(escape).collect()
}
