//! What is heard of Google's library, in every order it may come, and a stand-in for the
//! library that `tests/purchases_google_play.rs` plays its place with.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use placewright_payments::google_play::stand_in::{Device, Google};

use super::*;

const CANCELED: Code = Code(1);
const NETWORK_ERROR: Code = Code(12);

/// Writes down what it is asked.
#[derive(Clone, Default)]
struct Asked(Rc<RefCell<Vec<String>>>);

impl Library for Asked {
    fn price(&self, product: &str, monthly: bool) {
        let each = if monthly { " each month" } else { "" };
        self.0.borrow_mut().push(format!("price {product}{each}"));
    }

    fn buy(&self, sale: &StoreSale) {
        self.0.borrow_mut().push(format!("buy {}", sale.order));
    }

    fn look(&self) {
        self.0.borrow_mut().push("look".to_owned());
    }

    fn consume(&self, order: &str, token: &str) {
        self.0.borrow_mut().push(format!("consume {order} {token}"));
    }
}

fn store(ear: &Arc<Ear>) -> (Play<Asked, Arc<Ear>>, Asked) {
    let library = Asked::default();
    let ear = Arc::clone(ear);
    let store = Play {
        library: library.clone(),
        ear,
    };
    (store, library)
}

fn sale(order: &str) -> StoreSale {
    StoreSale {
        product: "product_71".to_owned(),
        account: "someone".to_owned(),
        order: order.to_owned(),
        monthly: false,
    }
}

fn purchase(order: &str, token: &str) -> StoreSaid {
    StoreSaid::Purchase {
        order: order.to_owned(),
        token: token.to_owned(),
    }
}

fn closed(order: &str) -> StoreSaid {
    StoreSaid::Closed {
        order: order.to_owned(),
    }
}

/// Whether what is heard is that the sale of `order` failed, and nothing else.
fn failed(said: &[StoreSaid], order: &str) -> bool {
    matches!(said, [StoreSaid::Failed { order: of, .. }] if of == order)
}

#[test]
fn a_price_is_told_or_why_there_is_none() {
    let ear = Arc::new(Ear::new());
    let (mut store, library) = store(&ear);
    store.price("product_71", false);
    assert_eq!(*library.0.borrow(), ["price product_71"]);
    assert_eq!(store.poll(), []);
    let product = || "product_71".to_owned();
    let price = |price: Option<&str>| StoreSaid::Price {
        product: product(),
        price: price.map(str::to_owned),
    };
    let (none, later) = (
        StoreSaid::NoStore { product: product() },
        StoreSaid::NotReached { product: product() },
    );
    for (code, found, told) in [
        (0, Some("3,49 €"), price(Some("3,49 €"))),
        (0, None, price(None)),
        (4, None, price(None)),
        (5, None, price(None)),
        (3, None, none.clone()),
        (-2, None, none),
        (-1, None, later.clone()),
        (2, None, later.clone()),
        (6, None, later.clone()),
        (12, None, later),
    ] {
        ear.heard(|heard| heard.price("product_71", Code(code), found.map(str::to_owned)));
        assert_eq!(store.poll(), [told], "{code}");
    }
}

#[test]
fn a_purchase_is_told_once_however_often_google_tells_of_it() {
    let ear = Arc::new(Ear::new());
    let (mut store, _) = store(&ear);
    store.buy(&sale("a1"));
    let tell = |handed: &str| ear.heard(|heard| heard.purchase("a1", handed.to_owned()));
    // As the sale ends, and as the player is back in the game.
    tell("t,pending,s");
    tell("t,pending,s");
    assert_eq!(store.poll(), [purchase("a1", "t,pending,s")]);
    tell("t,pending,s");
    ear.heard(|heard| heard.looked(Code::OK, false));
    assert_eq!(store.poll(), []);
    // Now that it is paid it is another.
    tell("t,paid,s");
    assert_eq!(store.poll(), [purchase("a1", "t,paid,s")]);
}

#[test]
fn what_is_told_while_nobody_asks_waits_for_the_next_client() {
    let ear = Arc::new(Ear::new());
    let (mut first, _) = store(&ear);
    first.buy(&sale("a1"));
    drop(first);
    ear.heard(|heard| heard.purchase("a1", "t,j,s".to_owned()));
    let (mut next, library) = store(&ear);
    next.unfinished();
    assert_eq!(*library.0.borrow(), ["look"]);
    ear.heard(|heard| heard.purchase("a1", "t,j,s".to_owned()));
    assert_eq!(next.poll(), [purchase("a1", "t,j,s")]);

    // One the client before was told of may never have reached a server.
    let (mut last, _) = store(&ear);
    last.unfinished();
    ear.heard(|heard| heard.purchase("a1", "t,j,s".to_owned()));
    assert_eq!(last.poll(), [purchase("a1", "t,j,s")]);
}

#[test]
fn a_sale_that_is_closed_is_so_once_google_says_that_nothing_was_bought() {
    let ear = Arc::new(Ear::new());
    let (mut store, _) = store(&ear);
    store.buy(&sale("a1"));
    ear.heard(|heard| heard.ended(CANCELED, ""));
    // Asked before the sale ended, which says nothing of it.
    ear.heard(|heard| heard.looked(Code::OK, false));
    assert_eq!(store.poll(), []);
    ear.heard(|heard| heard.looked(Code::OK, true));
    assert_eq!(store.poll(), [closed("a1")]);

    // Bought all the same, as in an app the player went to for it.
    store.buy(&sale("a2"));
    ear.heard(|heard| heard.ended(CANCELED, ""));
    ear.heard(|heard| heard.purchase("a2", "t,j,s".to_owned()));
    ear.heard(|heard| heard.looked(Code::OK, true));
    assert_eq!(store.poll(), [purchase("a2", "t,j,s")]);

    // Nobody knows: the order is not to be dropped.
    store.buy(&sale("a3"));
    ear.heard(|heard| heard.ended(CANCELED, ""));
    ear.heard(|heard| heard.looked(NETWORK_ERROR, true));
    assert!(failed(&store.poll(), "a3"));
}

#[test]
fn a_sale_that_fails_is_told_once_and_a_purchase_of_before_leaves_it_open() {
    let ear = Arc::new(Ear::new());
    let (mut store, _) = store(&ear);
    store.buy(&sale("a1"));
    for _ in 0..2 {
        ear.heard(|heard| heard.ended(Code(7), "it is owned"));
    }
    ear.heard(|heard| heard.looked(Code::OK, true));
    assert!(failed(&store.poll(), "a1"));
    // None is open.
    ear.heard(|heard| heard.ended(CANCELED, ""));
    ear.heard(|heard| heard.looked(Code::OK, true));
    assert_eq!(store.poll(), []);

    store.buy(&sale("a2"));
    ear.heard(|heard| heard.purchase("a0", "old,j,s".to_owned()));
    ear.heard(|heard| heard.ended(CANCELED, ""));
    ear.heard(|heard| heard.looked(Code::OK, true));
    assert_eq!(store.poll(), [purchase("a0", "old,j,s"), closed("a2")]);
}

#[test]
fn only_what_is_consumed_is_finished() {
    let ear = Arc::new(Ear::new());
    let (mut store, library) = store(&ear);
    store.finish("a1", "token.1-of_play,json,signature");
    assert_eq!(*library.0.borrow(), ["consume a1 token.1-of_play"]);
    for code in [NETWORK_ERROR, Code(-1), Code(3), Code(5), Code(6)] {
        ear.heard(|heard| heard.consumed("a1", code));
        assert_eq!(store.poll(), [], "{code:?}");
    }
    let order = "a1".to_owned();
    for code in [Code::OK, Code::ITEM_NOT_OWNED] {
        ear.heard(|heard| heard.consumed("a1", code));
        let order = order.clone();
        assert_eq!(store.poll(), [StoreSaid::Finished { order }]);
    }
}

/// Google's library as `Billing` passes its answers on: what Google Play on a device says, by
/// the library's own codes, and everything twice, as a player who comes back to the game has
/// it asked again.
struct StandIn {
    device: RefCell<Device>,
    ear: Arc<Ear>,
}

impl StandIn {
    fn pass(&self) {
        let said = self.device.borrow_mut().poll();
        self.ear.heard(|heard| {
            for said in said {
                match said {
                    StoreSaid::Price { product, price } => heard.price(&product, Code::OK, price),
                    StoreSaid::Purchase { order, token } => {
                        heard.purchase(&order, token.clone());
                        heard.purchase(&order, token);
                        heard.looked(Code::OK, false);
                    }
                    StoreSaid::Closed { .. } => {
                        heard.ended(CANCELED, "");
                        heard.looked(Code::OK, true);
                    }
                    StoreSaid::Failed { why, .. } => {
                        heard.ended(Code(6), &why);
                        heard.ended(Code(6), &why);
                        heard.looked(Code::OK, true);
                    }
                    StoreSaid::Finished { order } => heard.consumed(&order, Code::OK),
                    StoreSaid::NoStore { .. } | StoreSaid::NotReached { .. } => {}
                }
            }
        });
    }
}

impl Library for Rc<StandIn> {
    fn price(&self, product: &str, monthly: bool) {
        self.device.borrow_mut().price(product, monthly);
    }

    fn buy(&self, sale: &StoreSale) {
        self.device.borrow_mut().buy(sale);
    }

    fn look(&self) {
        self.device.borrow_mut().unfinished();
    }

    fn consume(&self, order: &str, token: &str) {
        self.device.borrow_mut().finish(order, token);
    }
}

/// The store the player has on a device, in a process that has just begun.
pub fn on_phone(google: &Google, device: u32) -> Box<dyn DeviceStore> {
    let ear = Arc::new(Ear::new());
    let library = Rc::new(StandIn {
        device: RefCell::new(google.on_device(device)),
        ear: Arc::clone(&ear),
    });
    Box::new(OnPhone {
        play: Play { library, ear },
    })
}

/// The player's own store on a phone, over the stand-in for Google's library.
struct OnPhone {
    play: Play<Rc<StandIn>, Arc<Ear>>,
}

impl DeviceStore for OnPhone {
    fn price(&mut self, product: &str, monthly: bool) {
        self.play.price(product, monthly);
    }

    fn buy(&mut self, sale: &StoreSale) {
        self.play.buy(sale);
    }

    fn unfinished(&mut self) {
        self.play.unfinished();
    }

    fn finish(&mut self, order: &str, token: &str) {
        self.play.finish(order, token);
    }

    fn poll(&mut self) -> Vec<StoreSaid> {
        self.play.library.pass();
        self.play.poll()
    }
}
