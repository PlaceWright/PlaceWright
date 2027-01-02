//! The providers a game chose, with their settings, as a hosted game has them: read from a file
//! beside the server's own settings, which no client is ever given.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::mpsc::{channel, Receiver, Sender};

use placewright_roles::{
    hex, month_after, Begun, Bill, Checkout, Goods, Heard, Looked, Offer, Order, OrderId, Platform,
    Standing, Stands, Subscription, SubscriptionId, Taken, Tend, Tended, Told, Went, RELAY,
};
use toml_edit::{DocumentMut, Item};

use crate::renewals::Tellers;
use crate::{env_var, providers, Asks, Provider, Relay, Settings, Teller, Use};

/// The providers and their settings.
#[derive(Clone)]
pub struct Till(Vec<(&'static dyn Provider, Settings)>);

impl Till {
    /// Of several that serve one platform, the first is who its players pay through.
    pub fn new(each: Vec<(&'static dyn Provider, Settings)>) -> Till {
        Till(each)
    }

    pub fn providers(&self) -> impl Iterator<Item = &'static dyn Provider> + '_ {
        self.0.iter().map(|(provider, _)| *provider)
    }

    /// The providers as people know them: `PayPal and Another`.
    pub fn titles(&self) -> String {
        let titles: Vec<_> = self.providers().map(Provider::title).collect();
        titles.join(" and ")
    }

    /// Reads a file: the names of the providers, and a table of each name with its settings.
    /// A secret that is not in it is looked for with `var`, by the name [`env_var`] gives.
    pub fn read(text: &str, var: impl Fn(&str) -> Option<String>) -> Result<Till, String> {
        Till::read_among(text, var, providers())
    }

    /// As [`read`](Self::read), of a game that may choose among `known`.
    pub fn read_among(
        text: &str,
        var: impl Fn(&str) -> Option<String>,
        known: &[&'static dyn Provider],
    ) -> Result<Till, String> {
        let document: DocumentMut = text.parse().map_err(|error: toml_edit::TomlError| {
            format!("it is not TOML: {}", error.message())
        })?;
        let text = |item: Option<&Item>| item.and_then(Item::as_str).map(str::to_owned);
        let names = match document.get("providers") {
            Some(list) => list.as_array().and_then(|list| {
                let names = list.iter().map(|name| name.as_str().map(str::to_owned));
                names.collect::<Option<Vec<_>>>()
            }),
            None => text(document.get("provider")).map(|name| vec![name]),
        };
        let names = names.filter(|names| !names.is_empty());
        let names = names.ok_or("it names no `provider`")?;
        let mut each: Vec<(&'static dyn Provider, Settings)> = Vec::new();
        for name in names {
            let provider = known.iter().copied().find(|one| one.name() == name);
            let provider =
                provider.ok_or_else(|| format!("there is no payment provider `{name}`"))?;
            if each.iter().any(|(one, _)| one.name() == name) {
                return Err(format!("it names `{name}` twice"));
            }
            each.push((provider, settings(&document, provider, &var)?));
        }
        Ok(Till::new(each))
    }

    /// The file [`read`](Self::read) reads. A secret that is not given is a line to fill in.
    pub fn write(&self) -> String {
        let quoted = |text: &str| toml_edit::Value::from(text).to_string();
        let names: Vec<_> = self.providers().map(|one| quoted(one.name())).collect();
        let mut text = match &*names {
            [name] => format!("provider = {name}\n"),
            names => format!("providers = [{}]\n", names.join(", ")),
        };
        for (provider, settings) in &self.0 {
            let _ = write!(text, "\n[{}]\n", provider.name());
            for field in provider.fields() {
                if !field.is_for(&[Use::Hosted]) {
                    continue;
                }
                let _ = match field.given(settings) {
                    Some(given) => writeln!(text, "{} = {}", field.key, quoted(given)),
                    None => writeln!(
                        text,
                        "# {} = \"\"   # fill in, or give it in {}",
                        field.key,
                        env_var(*provider, field)
                    ),
                };
            }
        }
        text
    }

    /// The providers that players subscribe through, each with who asks it, by its name.
    pub fn renewers(&self, asks: impl Fn(&dyn Provider) -> Box<dyn Asks>) -> Tellers {
        let each = self.0.iter();
        let each = each.filter(|(provider, _)| provider.subscribes(Use::Hosted));
        each.map(|(provider, settings)| (provider.name(), provider.open(settings, asks(*provider))))
            .collect()
    }

    /// Goes to work. `asks` is how each provider reaches its servers.
    pub fn open(&self, asks: impl Fn(&dyn Provider) -> Box<dyn Asks>) -> Result<Cashier, String> {
        let counters = self.0.iter().map(|(provider, settings)| {
            let teller = provider.open(settings, asks(*provider));
            counter(*provider, teller, Use::Hosted)
        });
        Cashier::start(counters.collect(), false)
    }
}

/// How a game sells that is played on the player's own machine alone: by a relay on a page, by
/// the store of the device, or by both, each where it serves. Nothing of it is a secret.
#[derive(Clone, Default)]
pub struct Alone {
    pub relay: Option<Relay>,
    /// The providers that need no relay, with what they need in such a game.
    pub stores: Vec<(&'static dyn Provider, Settings)>,
}

impl Alone {
    /// Whether nothing can be bought.
    pub fn is_empty(&self) -> bool {
        self.relay.is_none() && self.stores.is_empty()
    }

    /// Goes to work. `asks` is how the relay is reached.
    pub fn open(&self, asks: Box<dyn Asks>) -> Result<Cashier, String> {
        let relay = self.relay.iter().zip([asks]);
        let mut counters = relay
            .map(|(relay, asks)| relay.counter(asks))
            .collect::<Result<Vec<_>, _>>()?;
        for (provider, settings) in &self.stores {
            let teller = provider.open_alone(settings);
            let no = || format!("{} needs a relay", provider.title());
            counters.push(counter(*provider, teller.ok_or_else(no)??, Use::Alone));
        }
        Cashier::start(counters, true)
    }

    /// Who is asked about the subscriptions of players who are not here, each by its name.
    /// `asks` is how the relay is reached.
    pub fn renewers(&self, asks: impl Fn() -> Box<dyn Asks>) -> Result<Tellers, String> {
        let counters = self.relay.iter().map(|relay| relay.counter(asks()));
        counters
            .map(|counter| counter.map(|one| (one.name, one.teller)))
            .collect()
    }
}

/// A provider about to go to work.
fn counter(provider: &'static dyn Provider, teller: Box<dyn Teller>, how: Use) -> Counter {
    Counter {
        name: provider.name(),
        platforms: provider.platforms(),
        product: Box::new(move |goods, item| provider.product(goods, item)),
        believes: Box::new(|_, record| record),
        subscribes: provider.subscribes(how),
        teller,
    }
}

/// What the file says to one provider.
fn settings(
    document: &DocumentMut,
    provider: &'static dyn Provider,
    var: &dyn Fn(&str) -> Option<String>,
) -> Result<Settings, String> {
    let name = provider.name();
    let mut settings = Settings::new();
    let fields = provider.fields().iter();
    for field in fields.filter(|field| field.is_for(&[Use::Hosted])) {
        let given = document.get(name).and_then(|table| table.get(field.key));
        let given = given.and_then(Item::as_str).map(str::to_owned);
        let given = given.filter(|given| !given.is_empty());
        let given = match field.secret {
            true => given.or_else(|| var(&env_var(provider, field))),
            false => given,
        };
        if let Some(given) = given {
            settings.insert(field.key.to_owned(), given);
        }
        let Some(given) = field.given(&settings) else {
            let or = match field.secret {
                true => format!(", and nor does {}", env_var(provider, field)),
                false => String::new(),
            };
            return Err(format!("`{name}.{}` says nothing{or}", field.key));
        };
        (field.check)(given).map_err(|why| format!("`{name}.{}` {why}", field.key))?;
    }
    Ok(settings)
}

/// Takes what is not to be believed out of a record: see [`Checkout::believed`].
type Believes = Box<dyn Fn(&SubscriptionId, Subscription) -> Subscription>;

/// One who takes payments, about to go to work.
pub(crate) struct Counter {
    /// What its orders say they are paid through.
    pub name: &'static str,
    pub platforms: &'static [Platform],
    /// See [`Provider::product`].
    pub product: Box<dyn Fn(Goods, i64) -> Option<String>>,
    pub believes: Believes,
    /// See [`Provider::subscribes`].
    pub subscribes: bool,
    pub teller: Box<dyn Teller>,
}

/// One at work.
struct Served {
    name: &'static str,
    platforms: &'static [Platform],
    product: Box<dyn Fn(Goods, i64) -> Option<String>>,
    believes: Believes,
    subscribes: bool,
    asked: Sender<Work>,
}

impl Cashier {
    /// Puts each to work on a thread of its own, which waits for the provider, so that one
    /// that is slow holds up no other. The threads end with what is returned.
    pub(crate) fn start(counters: Vec<Counter>, is_alone: bool) -> Result<Cashier, String> {
        let (said, heard) = channel();
        let mut served = Vec::new();
        for counter in counters {
            let (asked, work) = channel::<Work>();
            let (mut teller, said) = (counter.teller, said.clone());
            let run = move || {
                while let Ok(work) = work.recv() {
                    let answer = match work {
                        Work::Begin(bill) => {
                            let begun = teller.begin(&bill);
                            Heard::Begun(bill.order, begun)
                        }
                        Work::Look(id, order) => {
                            let looked = teller.look(&id, &order);
                            Heard::Looked(id, looked)
                        }
                        Work::Tend(id, record, what, now_ms) => {
                            let tended = teller.tend(&id, &record, what, now_ms);
                            Heard::Tended(id, record.unique, tended)
                        }
                    };
                    if said.send(answer).is_err() {
                        return;
                    }
                }
            };
            std::thread::Builder::new()
                .name("payments".to_owned())
                .spawn(run)
                .map_err(|error| format!("cannot start the payments' thread: {error}"))?;
            served.push(Served {
                name: counter.name,
                platforms: counter.platforms,
                product: counter.product,
                believes: counter.believes,
                subscribes: counter.subscribes,
                asked,
            });
        }
        Ok(Cashier {
            served,
            is_alone,
            said,
            heard,
        })
    }

    /// Who takes the payment of an order. One from before orders said so was paid on a page.
    fn by(&self, through: &str) -> Option<&Served> {
        let is_by = |one: &&Served| match through {
            "" => one.platforms.contains(&Platform::Desktop),
            name => one.name == name,
        };
        self.served.iter().find(is_by)
    }
}

enum Work {
    Begin(Bill),
    Look(OrderId, Order),
    Tend(SubscriptionId, Subscription, Tend, u64),
}

/// The payment providers a game chose, or the relay to one, at work for a game server.
pub struct Cashier {
    served: Vec<Served>,
    /// Whether the one player of this machine is all there is.
    is_alone: bool,
    said: Sender<Heard>,
    heard: Receiver<Heard>,
}

/// A part of an order's id: 128 random bits.
pub(crate) fn unique() -> String {
    let mut bytes = [0; 16];
    // The system's own source, which does not fail on a machine that runs.
    let _ = getrandom::fill(&mut bytes);
    hex::encode(&bytes)
}

impl Checkout for Cashier {
    fn unique(&mut self) -> String {
        unique()
    }

    fn offer(&self, platform: Platform, goods: Goods, item: i64) -> Option<Offer> {
        let mut served = self.served.iter();
        let by = served.find(|one| one.platforms.contains(&platform))?;
        Some(Offer {
            through: by.name.to_owned(),
            product: (by.product)(goods, item),
        })
    }

    fn title(&self, through: &str) -> String {
        let by = known(through).map(|by| by.title());
        by.unwrap_or(through).to_owned()
    }

    fn wants_account(&self) -> bool {
        !self.is_alone
    }

    fn cancelled_by_hand(&self, through: &str) -> Option<String> {
        let by = known(through).filter(|_| self.is_alone);
        by.and_then(|by| by.cancelled_at()).map(str::to_owned)
    }

    fn believed(&self, id: &SubscriptionId, record: Subscription) -> Subscription {
        match self.served.iter().find(|one| one.name == record.through) {
            Some(by) => (by.believes)(id, record),
            None => record,
        }
    }

    fn offer_subscription(&self, platform: Platform, item: i64) -> Result<Offer, String> {
        let mut served = self.served.iter();
        let by = served.find(|one| one.platforms.contains(&platform));
        match by.filter(|by| by.subscribes) {
            Some(by) => Ok(Offer {
                through: by.name.to_owned(),
                product: (by.product)(Goods::Subscription, item),
            }),
            None => Err(format!(
                "Subscriptions cannot be bought in this game {}.",
                platform.words()
            )),
        }
    }

    fn tend(&mut self, id: &SubscriptionId, record: &Subscription, what: Tend, now_ms: u64) {
        let _ = match self.by(&record.through) {
            Some(by) => {
                let work = Work::Tend(id.clone(), record.clone(), what, now_ms);
                by.asked.send(work).is_ok()
            }
            None => {
                let said = Tended::Unknown(nobody(&record.through));
                let said = Heard::Tended(id.clone(), record.unique.clone(), said);
                self.said.send(said).is_ok()
            }
        };
    }

    fn begin(&mut self, bill: &Bill) {
        let _ = match self.by(&bill.through) {
            Some(by) => by.asked.send(Work::Begin(bill.clone())).is_ok(),
            None => {
                let why = Err(nobody(&bill.through));
                let said = Heard::Begun(bill.order.clone(), why);
                self.said.send(said).is_ok()
            }
        };
    }

    fn look(&mut self, id: &OrderId, order: &Order) {
        let _ = match self.by(&order.through) {
            Some(by) => {
                let work = Work::Look(id.clone(), order.clone());
                by.asked.send(work).is_ok()
            }
            // The order is kept: a server that has the provider's settings may come.
            None => {
                let said = Looked::Unknown(nobody(&order.through));
                self.said.send(Heard::Looked(id.clone(), said)).is_ok()
            }
        };
    }

    fn poll(&mut self) -> Vec<Heard> {
        self.heard.try_iter().collect()
    }
}

/// The provider that an order or a subscription says it is paid through. A relay does not say
/// whose it is, and there is one provider that has any.
fn known(through: &str) -> Option<&'static dyn Provider> {
    match through {
        RELAY => providers().iter().copied().find(|by| by.relay().is_some()),
        name => crate::provider(name),
    }
}

/// Why an order cannot be asked after here.
fn nobody(through: &str) -> String {
    format!("this server has no settings for `{through}`, which it is paid through")
}

/// Purchases nobody is charged for, for a place played from its file, as Studio has them.
#[derive(Default)]
pub struct Practice(VecDeque<Heard>);

impl Checkout for Practice {
    fn unique(&mut self) -> String {
        unique()
    }

    fn offer(&self, _: Platform, _: Goods, _: i64) -> Option<Offer> {
        Some(Offer {
            through: "test".to_owned(),
            product: None,
        })
    }

    fn begin(&mut self, bill: &Bill) {
        let begun = Heard::Begun(bill.order.clone(), Ok(Begun::Paid));
        self.0.push_back(begun);
    }

    fn offer_subscription(&self, platform: Platform, item: i64) -> Result<Offer, String> {
        let offer = self.offer(platform, Goods::Subscription, item);
        offer.ok_or_else(String::new)
    }

    fn wants_account(&self) -> bool {
        false
    }

    /// A test subscription is paid each month from when it was begun, by nobody.
    fn tend(&mut self, id: &SubscriptionId, record: &Subscription, what: Tend, now_ms: u64) {
        let said = match &*record.through {
            "test" => {
                let is_over = what == Tend::Cancel || record.standing == Standing::Cancelled;
                let mut payments = Vec::new();
                let mut at_ms = record.made_ms;
                while at_ms <= now_ms && payments.len() < 1000 {
                    payments.push(Taken {
                        receipt: format!("test-{}-{}", record.unique, payments.len() + 1),
                        at_ms,
                        amount: record.amount,
                        went: Went::Paid,
                    });
                    at_ms = month_after(at_ms);
                }
                if record.standing == Standing::Cancelled {
                    payments.clear();
                }
                Tended::Told(Told {
                    stands: if is_over {
                        Stands::Cancelled
                    } else {
                        Stands::Active
                    },
                    next_ms: Some(at_ms),
                    until_ms: None,
                    failed: false,
                    is_test: false,
                    payments,
                    proof: None,
                })
            }
            other => Tended::Unknown(nobody(other)),
        };
        let said = Heard::Tended(id.clone(), record.unique.clone(), said);
        self.0.push_back(said);
    }

    fn look(&mut self, id: &OrderId, _: &Order) {
        self.0.push_back(Heard::Looked(id.clone(), Looked::Waiting));
    }

    fn poll(&mut self) -> Vec<Heard> {
        self.0.drain(..).collect()
    }

    fn is_test(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::Fake;
    use crate::fake_store::{self, FakeStore};
    use crate::provider;
    use crate::stand_in::settings;

    #[test]
    fn a_till_is_read_as_it_was_written_and_a_secret_may_be_elsewhere() {
        let paypal = provider("paypal").unwrap();
        let none = |_: &str| None;
        let till = Till::new(vec![(paypal, settings())]);
        let read = Till::read(&till.write(), none).unwrap();
        assert_eq!(read.0[0].1, settings());

        let mut open = settings();
        let secret = open.remove("secret").unwrap();
        let text = Till::new(vec![(paypal, open)]).write();
        assert!(!text.contains(&secret), "{text}");
        let why = Till::read(&text, none).err().unwrap();
        assert!(why.contains("PLACEWRIGHT_PAYPAL_SECRET"), "{why}");
        let var = |name: &str| (name == "PLACEWRIGHT_PAYPAL_SECRET").then(|| secret.clone());
        assert_eq!(Till::read(&text, var).unwrap().0[0].1, settings());

        let odd = till.write().replace("sandbox", "moon");
        let why = Till::read(&odd, none).err().unwrap();
        assert!(why.contains("must be live or sandbox"), "{why}");
        assert!(Till::read("provider = \"pigeon\"", none).is_err());
    }

    #[test]
    fn a_till_may_hold_several_each_serving_its_own_platforms() {
        let paypal = provider("paypal").unwrap();
        let known: [&'static dyn Provider; 3] = [paypal, &FakeStore, &Fake];
        let none = |_: &str| None;
        let till = Till::new(vec![
            (&FakeStore, fake_store::settings()),
            (paypal, settings()),
        ]);
        let text = till.write();
        assert!(
            text.starts_with("providers = [\"fake-store\", \"paypal\"]\n"),
            "{text}"
        );
        let read = Till::read_among(&text, none, &known).unwrap();
        assert_eq!(read.write(), text);
        assert_eq!(read.titles(), "Fake store and PayPal");

        let cashier = read.open(|_| Box::new(crate::Internet::default())).unwrap();
        let through = |platform| {
            let offer = cashier.offer(platform, Goods::Product, 71).unwrap();
            (offer.through, offer.product)
        };
        let page = ("paypal".to_owned(), None);
        assert_eq!(through(Platform::Desktop), page);
        assert_eq!(through(Platform::Browser), page);
        let store = Some("product_71".to_owned());
        assert_eq!(through(Platform::Android), ("fake-store".to_owned(), store));
        // One from before orders named their provider was paid on a page.
        assert_eq!(cashier.by("").map(|one| one.name), Some("paypal"));
        assert!(cashier.by("pigeon").is_none());

        for (wrong, says) in [
            ("providers = []", "names no `provider`"),
            ("providers = [1]", "names no `provider`"),
            ("providers = [\"pigeon\"]", "no payment provider `pigeon`"),
            (
                "providers = [\"paypal\", \"fake-store\"]",
                "`paypal.client-id` says nothing",
            ),
            (&*text.replace("\"fake-store\"", "\"paypal\""), "twice"),
        ] {
            let why = Till::read_among(wrong, none, &known).err().unwrap();
            assert!(why.contains(says), "{why}");
        }
    }
}
