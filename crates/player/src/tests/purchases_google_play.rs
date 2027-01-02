//! The place in `fixtures/places/18-purchases` on a phone, selling by Google Play: hosted,
//! where the server asks Google and consumes, and played alone, where the game goes by
//! Google's signature and the app consumes. Google and its library in the app are played by
//! stand-ins, and what the player makes of the library's answers is its own.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::LazyLock;

use placewright_pack::{Index, MemoryFetch, Sides};
use placewright_payments::fake_store::Goes;
use placewright_payments::google_play::stand_in::{key_file, settings, Google};
use placewright_payments::google_play::GooglePlay;
use placewright_payments::{provider, Provider, Till};
use placewright_roles::{Checkout, DeviceStore, Goods, Platform, StoreSaid, StoreSale};
use placewright_testkit::keys::RsaKey;

use super::purchases_place::*;
use super::*;
use crate::machine::store::tests::on_phone;
use crate::session::roles::sells_of;

pub(super) const APP: &str = "com.studio.purchases";
/// The stand-in's name for the first purchase.
const FIRST: &str = "token.1-of_play";

pub(super) static ACCOUNT: LazyLock<RsaKey> = LazyLock::new(RsaKey::make);
pub(super) static LICENCE: LazyLock<RsaKey> = LazyLock::new(RsaKey::make);

#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    Hosted,
    Alone,
}

/// The game, and the one who plays it on their phone.
struct Phone {
    how: How,
    google: Google,
    pack: MemoryFetch,
    store: Shared,
    pair: Pair,
}

/// How the game sells, as its server or the game played alone opens it.
fn opened(how: How, google: &Google) -> Box<dyn Checkout> {
    let asks = Box::new(google.clone());
    let cashier = match how {
        How::Hosted => {
            let settings = settings(APP, &key_file(&ACCOUNT.pem()), "");
            Till::new(vec![(&GooglePlay, settings)]).open(|_| asks.clone())
        }
        How::Alone => alone(&LICENCE.public()).open(asks),
    };
    Box::new(cashier.unwrap())
}

/// The index of a pack that holds nothing.
fn empty() -> Index {
    let pack = placewright_pack::PackBuilder::new().build("test", Sides::BOTH);
    pack.unwrap().index
}

/// What the game played alone sells by, read from the index of its pack.
fn alone(licence: &str) -> placewright_payments::Alone {
    let mut index = empty();
    let settings = settings(APP, "", licence);
    index.stores.insert(GooglePlay.name().to_owned(), settings);
    let index = Index::parse(index.write().as_bytes()).unwrap();
    sells_of(&index, &[provider("paypal").unwrap(), &GooglePlay])
}

impl Phone {
    fn new(how: How) -> Phone {
        let sign = |text: &[u8]| LICENCE.sign_sha1(text);
        let google = Google::new(&[APP], &ACCOUNT.public(), sign);
        google.prices(&[
            ("product_3754210372", "3,49 €"),
            ("product_3754210613", "1,79 €"),
            ("pass_2134460523", "13,99 €"),
        ]);
        google.goes(Goes::Bought);
        let (pack, store) = (pack(), Shared::new());
        let pair = played(how, &google, &pack, &store);
        Phone {
            how,
            google,
            pack,
            store,
            pair,
        }
    }

    /// The game stops as it is, and is played again.
    fn again(&mut self) {
        self.pair = played(self.how, &self.google, &self.pack, &self.store);
    }

    fn buy(&mut self, button: &str) {
        prompt(&mut self.pair, button);
        press(&mut self.pair, "Buy");
    }

    fn until(&mut self, what: &str, so: impl Fn(&Pair) -> bool) {
        let what = format!("{what}, {:?}", self.how);
        until(&mut self.pair, &what, so);
    }

    /// Nothing more comes of it, here or the next time.
    fn stays(&mut self, coins: u32) {
        for _ in 0..2 {
            self.pair.fed_frames(A_WHILE);
            assert_eq!(label(&self.pair, "Coins"), format!("Coins: {coins}"));
            self.again();
        }
    }
}

fn played(how: How, google: &Google, pack: &MemoryFetch, store: &Shared) -> Pair {
    playing_on(pack, store, opened(how, google), Some(on_phone(google, 1)))
}

const BOTH: [How; 2] = [How::Hosted, How::Alone];

#[test]
fn what_is_bought_is_given_once_and_consumed() {
    for how in BOTH {
        let mut phone = Phone::new(how);
        assert_eq!(prompt(&mut phone.pair, "BuyCoins")[1], "3,49 €");
        press(&mut phone.pair, "Buy");
        phone.until("the coins are given", has_coins(100));
        assert_eq!(phone.google.consumed(), 1);
        press(&mut phone.pair, "Close");
        // It was consumed, so it can be bought again.
        phone.buy("BuyCoins");
        phone.until("more coins are given", has_coins(200));
        // It was told of more than once, and handed in once.
        let printed = phone.pair.server_printed();
        let again = printed.iter().filter(|line| line.contains("no such order"));
        assert_eq!(again.count(), 0, "{printed:?}");
        phone.stays(200);
        assert_eq!(phone.google.consumed(), 2);
        // No server of Google's is asked in a game played alone.
        assert_eq!(phone.google.asked() > 0, how == How::Hosted);
        let sale = phone.google.sales().remove(0);
        assert!(sale.account.len() <= 64 && sale.order.len() <= 64);
    }
}

#[test]
fn a_pass_is_owned_by_the_games_own_record() {
    for how in BOTH {
        let mut phone = Phone::new(how);
        phone.buy("BuyVip");
        let owned = |pair: &Pair| label(pair, "Passes").ends_with("Vip: owned");
        phone.until("it is owned", owned);
        assert_eq!(phone.google.consumed(), 1);
        phone.again();
        phone.until("it still is", owned);
    }
}

#[test]
fn what_was_consumed_as_the_game_stopped_is_given_once_the_next_time() {
    for how in BOTH {
        let mut phone = Phone::new(how);
        phone.google.lose_next_consume();
        phone.buy("BuyCoins");
        let google = phone.google.clone();
        phone.until("it is consumed", |_| google.consumed() == 1);
        assert_eq!(label(&phone.pair, "Coins"), "Coins: 0", "{how:?}");
        // The phone no longer knows of it. The order does.
        phone.again();
        phone.until("it is given", has_coins(100));
        phone.stays(100);
        assert_eq!(phone.google.consumed(), 1);
    }
}

#[test]
fn what_was_bought_as_the_game_stopped_is_given_once_the_next_time() {
    for how in BOTH {
        let mut phone = Phone::new(how);
        phone.google.goes(Goes::Open);
        phone.buy("BuyCoins");
        let google = phone.google.clone();
        phone.until("Google's screen is open", |_| !google.sales().is_empty());
        let sale = google.sales().remove(0);
        phone.again();
        google.sell(1, &sale);
        phone.again();
        phone.until("it is given", has_coins(100));
        phone.stays(100);
        assert_eq!(google.consumed(), 1);
    }
}

#[test]
fn what_could_not_be_consumed_is_given_when_it_is() {
    for how in BOTH {
        let mut phone = Phone::new(how);
        phone.google.fail_next_consume();
        phone.buy("BuyCoins");
        phone.until("it is given", has_coins(100));
        assert_eq!(phone.google.consumed(), 1);
        phone.stays(100);
    }
}

#[test]
fn what_is_paid_later_is_given_when_it_is() {
    for (how, in_game) in [
        (How::Hosted, true),
        (How::Hosted, false),
        (How::Alone, true),
        (How::Alone, false),
    ] {
        let mut phone = Phone::new(how);
        phone.google.goes(Goes::Pending);
        phone.buy("BuyCoins");
        phone.until("the player is told", |pair| {
            message(pair).contains("on its way")
        });
        phone.pair.fed_frames(2 * A_WHILE);
        assert_eq!(label(&phone.pair, "Coins"), "Coins: 0");
        phone.google.settle(FIRST, true);
        if !in_game {
            phone.again();
        }
        phone.until("it is given", has_coins(100));
        phone.stays(100);
        assert_eq!(phone.google.consumed(), 1);
    }
}

/// As a player joins, their order is found both among their orders and by what their phone
/// hands in for it. Looked at twice at once it could be given twice.
#[test]
fn an_order_found_in_two_ways_is_asked_after_once() {
    let mut phone = Phone::new(How::Hosted);
    phone.google.goes(Goes::Pending);
    phone.buy("BuyCoins");
    phone.until("it is known", |pair| message(pair).contains("on its way"));
    let before = phone.google.asked();
    phone.again();
    let google = phone.google.clone();
    // For an access token, and for the purchase.
    phone.until("it is asked after", |_| google.asked() >= before + 2);
    for _ in 0..20 {
        phone.pair.fed_frames(1);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(google.asked(), before + 2);
}

#[test]
fn a_test_purchase_is_told_from_a_real_one_in_the_log() {
    let mut phone = Phone::new(How::Hosted);
    phone.google.goes(Goes::Pending);
    phone.buy("BuyCoins");
    phone.until("it is known", |pair| message(pair).contains("on its way"));
    let said = |phone: &Phone| {
        let lines = phone.pair.server_printed();
        lines
            .iter()
            .filter(|line| line.contains("is a test"))
            .count()
    };
    phone.google.change(FIRST, |one| one.is_test = true);
    phone.google.settle(FIRST, true);
    phone.until("it is given", has_coins(100));
    assert_eq!(said(&phone), 1);
    press(&mut phone.pair, "Close");
    phone.google.goes(Goes::Bought);
    phone.buy("BuyCoins");
    phone.until("the real one is given", has_coins(200));
    assert_eq!(said(&phone), 1);
}

#[test]
fn what_was_not_bought_in_the_game_is_neither_given_nor_consumed() {
    for how in BOTH {
        let mut phone = Phone::new(how);
        let sale = StoreSale {
            product: "product_3754210372".to_owned(),
            account: String::new(),
            order: String::new(),
            monthly: false,
        };
        phone.google.sell(1, &sale);
        phone.again();
        phone.pair.fed_frames(A_WHILE);
        let printed = phone.pair.printed();
        let why = "was not made in this game";
        assert!(printed.iter().any(|line| line.contains(why)), "{printed:?}");
        phone.stays(0);
        assert_eq!(phone.google.consumed(), 0);
    }
}

/// A phone whose owner says what they like in the store's name.
#[derive(Clone, Default)]
pub(super) struct Cheat {
    pub(super) says: Rc<RefCell<Vec<StoreSaid>>>,
    pub(super) sales: Rc<RefCell<Vec<StoreSale>>>,
}

impl DeviceStore for Cheat {
    fn price(&mut self, product: &str, _: bool) {
        self.says.borrow_mut().push(StoreSaid::Price {
            product: product.to_owned(),
            price: Some("free".to_owned()),
        });
    }

    fn buy(&mut self, sale: &StoreSale) {
        self.sales.borrow_mut().push(sale.clone());
    }

    fn unfinished(&mut self) {}

    fn finish(&mut self, order: &str, _: &str) {
        let order = order.to_owned();
        self.says.borrow_mut().push(StoreSaid::Finished { order });
    }

    fn poll(&mut self) -> Vec<StoreSaid> {
        self.says.take()
    }
}

#[test]
fn a_purchase_google_did_not_sign_gives_nothing_in_a_game_played_alone() {
    let google = Google::new(&[APP], &ACCOUNT.public(), |text| LICENCE.sign_sha1(text));
    let forger = Google::new(&[APP], &ACCOUNT.public(), |text| ACCOUNT.sign_sha1(text));
    let (pack, store, cheat) = (pack(), Shared::new(), Cheat::default());
    let checkout = opened(How::Alone, &google);
    let mut pair = playing_on(&pack, &store, checkout, Some(Box::new(cheat.clone())));
    prompt(&mut pair, "BuyCoins");
    press(&mut pair, "Buy");
    until(&mut pair, "there is an order", |_| {
        !cheat.sales.borrow().is_empty()
    });
    let sale = cheat.sales.borrow()[0].clone();
    let refused = |pair: &Pair| {
        let lines = pair.server_printed();
        lines
            .iter()
            .filter(|line| line.contains("is refused"))
            .count()
    };
    let hands = |token: String| {
        let order = sale.order.clone();
        cheat.says.borrow_mut().extend([
            StoreSaid::Purchase {
                order: order.clone(),
                token,
            },
            // Saying that it is finished, which nobody asked for, helps nobody.
            StoreSaid::Finished { order },
        ]);
    };
    let forged = forger.handed(&forger.sell(1, &sale));
    let other = StoreSale {
        order: "ab".repeat(16),
        ..sale.clone()
    };
    let others = google.handed(&google.sell(1, &other));
    for (at, token) in [forged, others, "made-up".to_owned()]
        .into_iter()
        .enumerate()
    {
        hands(token);
        until(&mut pair, "it is refused", |pair| refused(pair) == at + 1);
    }
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Coins"), "Coins: 0");
    // The true one is still taken, once.
    hands(google.handed(&google.sell(1, &sale)));
    until(&mut pair, "its own is given", has_coins(100));
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Coins"), "Coins: 100");
}

#[test]
fn a_game_played_alone_sells_by_what_its_pack_says() {
    let google = Google::new(&[APP], "", |_| String::new());
    let on = |platform| {
        let sells = opened(How::Alone, &google);
        sells.offer(platform, Goods::Product, 71)
    };
    let offer = on(Platform::Android).unwrap();
    assert_eq!(offer.product.as_deref(), Some("product_71"));
    assert_eq!(on(Platform::Desktop), None);

    // One this build does not know is left out, and the pack is played all the same.
    let mut index = empty();
    index
        .stores
        .insert("another".to_owned(), Default::default());
    assert!(sells_of(&index, &[&GooglePlay]).is_empty());
    assert!(sells_of(&empty(), &[&GooglePlay]).is_empty());
}

/// A phone whose store tells no price: for good, or for now.
struct Shut {
    for_good: bool,
    says: Vec<StoreSaid>,
}

impl DeviceStore for Shut {
    fn price(&mut self, product: &str, _: bool) {
        let product = product.to_owned();
        self.says.push(match self.for_good {
            true => StoreSaid::NoStore { product },
            false => StoreSaid::NotReached { product },
        });
    }

    fn buy(&mut self, _: &StoreSale) {
        panic!("nothing was offered");
    }

    fn unfinished(&mut self) {}

    fn finish(&mut self, _: &str, _: &str) {}

    fn poll(&mut self) -> Vec<StoreSaid> {
        std::mem::take(&mut self.says)
    }
}

#[test]
fn a_phone_with_no_store_to_reach_is_told_so_and_plays_on() {
    for (for_good, told) in [
        (true, "Nothing can be bought on this device."),
        (false, "The store cannot be reached now. Try again later."),
    ] {
        let says = Vec::new();
        let phone: Box<dyn DeviceStore> = Box::new(Shut { for_good, says });
        let google = Google::new(&[APP], "", |_| String::new());
        let (pack, store) = (pack(), Shared::new());
        let mut pair = playing_on(&pack, &store, opened(How::Alone, &google), Some(phone));
        let [_, price, message] = prompt(&mut pair, "BuyCoins");
        assert_eq!((&*price, &*message), ("", told));
        press(&mut pair, "Close");
        assert!(!is_open(&pair));
        assert_eq!(label(&pair, "Coins"), "Coins: 0");
    }
}
