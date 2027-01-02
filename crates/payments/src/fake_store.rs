//! A provider that sells by a store of the player's device, for tests: no game can choose it
//! by name, as it is not in the list. Its servers, and the store on each device, are played by
//! a [`Shop`], of which a test holds a clone.
//!
//! It does what a true one must. The store keeps with a purchase the account and the order it
//! was told of; the server asks by the token that the device hands in, believes nothing else
//! of it, and only then finishes the purchase, after which the device hears no more of it.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use placewright_roles::{
    hex, Begun, Bill, DeviceStore, Goods, Looked, Order, OrderId, Platform, StoreSaid, StoreSale,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::{Asks, Fault, Field, Method, Provider, Reply, Request, Settings, Step, Teller, Use};

const ADDRESS: &str = "https://fake-store.example/purchases/";
const KEY: &str = "key";

/// The one developer it knows.
pub fn settings() -> Settings {
    Settings::from([(KEY.to_owned(), "a-store-key".to_owned())])
}

pub struct FakeStore;

impl Provider for FakeStore {
    fn name(&self) -> &'static str {
        "fake-store"
    }

    fn title(&self) -> &'static str {
        "Fake store"
    }

    fn fields(&self) -> &'static [Field] {
        &[Field {
            key: KEY,
            label: "Fake store key",
            hint: "a-store-key",
            help: "What the store knows the developer by.",
            choices: &[],
            needed: &[Use::Hosted],
            secret: true,
            check: |_| Ok(()),
        }]
    }

    fn platforms(&self) -> &'static [Platform] {
        &[Platform::Android]
    }

    fn product(&self, goods: Goods, item: i64) -> Option<String> {
        Some(format!("{}_{item}", goods.name()))
    }

    fn guide(&self) -> &'static [Step] {
        const { &[Step::plain("Make one up.")] }
    }

    fn check(&self, _: &Settings, _: &dyn Asks) -> Result<String, Fault> {
        Ok("The store knows you.".to_owned())
    }

    fn serves(&self, how: Use) -> Result<(), &'static str> {
        match how {
            Use::Hosted => Ok(()),
            Use::Alone => Err("The fake store sells nothing in a game played alone."),
        }
    }

    fn takes(&self, _: &str) -> bool {
        true
    }

    fn open(&self, settings: &Settings, asks: Box<dyn Asks>) -> Box<dyn Teller> {
        Box::new(AtWork {
            key: settings.get(KEY).cloned().unwrap_or_default(),
            asks,
        })
    }
}

struct AtWork {
    key: String,
    asks: Box<dyn Asks>,
}

/// What the store is told of a player: nothing it could know them by.
fn account_of(id: &OrderId) -> String {
    let name = format!("{}/{}", id.game.0, id.user);
    hex::encode(&Sha256::digest(name)[..16])
}

impl AtWork {
    fn call(&self, method: Method, path: &str) -> Result<Value, Looked> {
        let asked = self.asks.ask(&Request {
            method,
            address: format!("{ADDRESS}{path}"),
            headers: vec![("Authorization", self.key.clone())],
            body: String::new(),
        });
        let reply = asked.map_err(Looked::Unknown)?;
        match reply.status {
            200 => Ok(serde_json::from_str(&reply.body).unwrap_or_default()),
            404 => Err(Looked::NotIts(
                "the store knows no such purchase".to_owned(),
            )),
            status => Err(Looked::Unknown(format!("the store answered {status}"))),
        }
    }

    fn stands(&self, id: &OrderId, order: &Order) -> Result<Looked, Looked> {
        let token = order.token.as_deref().unwrap_or_default();
        if token.is_empty() || !token.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
            return Err(Looked::NotIts("it is no token of the store's".to_owned()));
        }
        let said = self.call(Method::Get, token)?;
        let is = |name: &str, what: &str| said[name].as_str() == Some(what);
        let ours = is("product", order.begun.as_deref().unwrap_or_default())
            && is("account", &account_of(id))
            && is("order", &id.unique);
        if !ours {
            return Err(Looked::NotIts(
                "the purchase is of another order".to_owned(),
            ));
        }
        Ok(match said["state"].as_str().unwrap_or_default() {
            "pending" => Looked::Coming,
            "cancelled" => Looked::Over("the purchase was cancelled".to_owned()),
            "bought" => {
                // One finished before is as paid: the server that did it may have stopped.
                if said["finished"] != true {
                    self.call(Method::Post, &format!("{token}/finish"))?;
                }
                Looked::Paid {
                    amount: None,
                    receipt: format!("STORE-{token}"),
                    is_test: false,
                }
            }
            other => Looked::Unknown(format!("the store says the purchase is `{other}`")),
        })
    }
}

impl Teller for AtWork {
    fn begin(&mut self, bill: &Bill) -> Result<Begun, String> {
        let product = FakeStore.product(bill.goods, bill.item);
        Ok(Begun::Store {
            product: product.ok_or("the store sells nothing of the kind")?,
            account: account_of(&bill.order),
        })
    }

    fn look(&mut self, id: &OrderId, order: &Order) -> Looked {
        self.stands(id, order).unwrap_or_else(|why| why)
    }
}

/// How the next purchases go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Goes {
    /// The store's screen stays open.
    #[default]
    Open,
    Bought,
    /// The player has agreed and pays later, as in cash.
    Pending,
    Closed,
    Failed,
}

struct Kept {
    sale: StoreSale,
    /// Whose device it was bought on.
    device: u32,
    state: &'static str,
    finished: bool,
}

#[derive(Default)]
struct State {
    prices: BTreeMap<String, String>,
    purchases: BTreeMap<String, Kept>,
    goes: Goes,
    /// Every sale a device asked for.
    sales: Vec<StoreSale>,
    asked: usize,
    finished: usize,
    loses: bool,
    down: bool,
}

/// The store: its servers, which game servers ask, and what sells on each device.
#[derive(Clone, Default)]
pub struct Shop(Arc<Mutex<State>>);

impl Shop {
    /// One that sells these at its own prices.
    pub fn new(prices: &[(&str, &str)]) -> Shop {
        let shop = Shop::default();
        let prices = prices
            .iter()
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()));
        shop.state().prices = prices.collect();
        shop
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The store as it is on one player's device.
    pub fn on_device(&self, device: u32) -> Device {
        Device {
            shop: self.clone(),
            device,
            says: Vec::new(),
        }
    }

    pub fn goes(&self, goes: Goes) {
        self.state().goes = goes;
    }

    /// A purchase made on a device that its client was not told of: its token.
    pub fn sell(&self, device: u32, sale: &StoreSale) -> String {
        self.keep(device, sale, "bought")
    }

    fn keep(&self, device: u32, sale: &StoreSale, state: &'static str) -> String {
        let mut shop = self.state();
        let token = format!("TOKEN{}", shop.purchases.len() + 1);
        let kept = Kept {
            sale: sale.clone(),
            device,
            state,
            finished: false,
        };
        shop.purchases.insert(token.clone(), kept);
        token
    }

    /// A payment that was to come has come, or never will.
    pub fn settle(&self, token: &str, comes: bool) {
        if let Some(kept) = self.state().purchases.get_mut(token) {
            kept.state = if comes { "bought" } else { "cancelled" };
        }
    }

    /// The next purchase is finished, and the server never hears that it is.
    pub fn lose_next_finish(&self) {
        self.state().loses = true;
    }

    pub fn break_down(&self, down: bool) {
        self.state().down = down;
    }

    /// Every sale the clients asked for.
    pub fn sales(&self) -> Vec<StoreSale> {
        self.state().sales.clone()
    }

    /// How often its servers were asked, and how many purchases were finished.
    pub fn asked(&self) -> usize {
        self.state().asked
    }

    pub fn finished(&self) -> usize {
        self.state().finished
    }
}

impl Asks for Shop {
    fn ask(&self, request: &Request) -> Result<Reply, String> {
        let mut state = self.state();
        state.asked += 1;
        if state.down {
            return Err("the connection was closed".to_owned());
        }
        let reply = |status, body: Value| {
            let body = body.to_string();
            Ok(Reply { status, body })
        };
        let key = request
            .headers
            .iter()
            .find(|(name, _)| *name == "Authorization");
        if key.is_none_or(|(_, key)| key != "a-store-key") {
            return reply(401, json!({}));
        }
        let path = request.address.strip_prefix(ADDRESS).unwrap_or_default();
        let (token, finishes) = match path.strip_suffix("/finish") {
            Some(token) => (token, true),
            None => (path, false),
        };
        let Some(kept) = state.purchases.get_mut(token) else {
            return reply(404, json!({}));
        };
        if finishes {
            let first = !std::mem::replace(&mut kept.finished, true);
            state.finished += usize::from(first);
            if std::mem::take(&mut state.loses) {
                return Err("the connection was closed".to_owned());
            }
            return reply(200, json!({}));
        }
        let said = json!({
            "product": kept.sale.product, "account": kept.sale.account,
            "order": kept.sale.order, "state": kept.state, "finished": kept.finished,
        });
        reply(200, said)
    }
}

/// See [`Shop::on_device`].
pub struct Device {
    shop: Shop,
    device: u32,
    says: Vec<StoreSaid>,
}

impl DeviceStore for Device {
    fn price(&mut self, product: &str, _: bool) {
        self.says.push(StoreSaid::Price {
            product: product.to_owned(),
            price: self.shop.state().prices.get(product).cloned(),
        });
    }

    fn buy(&mut self, sale: &StoreSale) {
        let goes = {
            let mut state = self.shop.state();
            state.sales.push(sale.clone());
            state.goes
        };
        let order = sale.order.clone();
        let bought = |state| {
            let token = self.shop.keep(self.device, sale, state);
            StoreSaid::Purchase {
                order: order.clone(),
                token,
            }
        };
        let said = match goes {
            Goes::Open => return,
            Goes::Bought => bought("bought"),
            Goes::Pending => bought("pending"),
            Goes::Closed => StoreSaid::Closed { order },
            Goes::Failed => StoreSaid::Failed {
                order,
                why: "it is out of order".to_owned(),
            },
        };
        self.says.push(said);
    }

    fn unfinished(&mut self) {
        let state = self.shop.state();
        let own = state.purchases.iter().filter(|(_, kept)| {
            kept.device == self.device && !kept.finished && kept.state != "cancelled"
        });
        let own = own.map(|(token, kept)| StoreSaid::Purchase {
            order: kept.sale.order.clone(),
            token: token.clone(),
        });
        self.says.extend(own);
    }

    // The server finishes what this store sold.
    fn finish(&mut self, _: &str, _: &str) {}

    fn poll(&mut self) -> Vec<StoreSaid> {
        std::mem::take(&mut self.says)
    }
}
