//! Players on several platforms in one server of the place in
//! `fixtures/places/18-purchases`, each paying through the provider that serves theirs:
//! PayPal by a page, and a provider that sells by a store of the player's device. Both are
//! played by stand-ins.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_pack::{Loader, Location, MemoryFetch};
use placewright_payments::fake_store::{self, FakeStore, Goes, Shop};
use placewright_payments::stand_in::{self, StandIn};
use placewright_payments::{Provider, Settings, Till};
use placewright_roles::{Checkout, DeviceStore, Platform, StoreSaid, StoreSale};
use placewright_script::{ShopPrompt, ShopState};
use placewright_simulation::details::DetailFeed;

use super::purchases_place::{pack, Shared, PANEL, PLACE_FILE};
use super::*;
use crate::client::{ContentFeed, FontFeed};

const COINS: u64 = 3_754_210_372;
const CHEST: u64 = 3_754_210_613;
const VIP: u64 = 2_134_460_523;

/// Long enough for the server to look at its orders again.
const A_WHILE: usize = 400;

/// A player's device and what runs on it.
struct Shopper {
    client: Client,
    output: Output,
    name: &'static str,
}

/// The game with its providers, one server of it at a time, and who plays on that.
struct Mall {
    pack: MemoryFetch,
    store: Shared,
    paypal: StandIn,
    shop: Shop,
    /// Which of the two the game has.
    has: [bool; 2],
    network: LoopbackNetwork,
    server: GameServer,
    said: Output,
    players: Vec<Shopper>,
}

fn shop() -> Shop {
    Shop::new(&[
        ("product_3754210372", "3,49 €"),
        ("product_3754210613", "1,79 €"),
        ("pass_2134460523", "13,99 €"),
    ])
}

impl Mall {
    /// A game that sells through PayPal, the store or both.
    fn new(has: [bool; 2]) -> Mall {
        let (pack, store) = (pack(), Shared::new());
        let (paypal, shop) = (StandIn::default(), shop());
        let network = LoopbackNetwork::new();
        let checkout = open(has, &paypal, &shop);
        let (server, said) = start(&network, &pack, &store, checkout);
        Mall {
            pack,
            store,
            paypal,
            shop,
            has,
            network,
            server,
            said,
            players: Vec::new(),
        }
    }

    /// The server stops as it is, with all its players, and another starts.
    fn restart(&mut self) {
        self.players.clear();
        self.network = LoopbackNetwork::new();
        let checkout = open(self.has, &self.paypal, &self.shop);
        (self.server, self.said) = start(&self.network, &self.pack, &self.store, checkout);
    }

    /// Lets a player in whose client says it is on `platform`, with the store its device has.
    fn join(
        &mut self,
        name: &'static str,
        platform: Platform,
        store: Option<Box<dyn DeviceStore>>,
    ) -> usize {
        let (mut client, output) = visitor(Box::new(self.network.connect("game").unwrap()));
        let loader = || Loader::new(Box::new(self.pack.clone()), Location::Folder("pack".into()));
        client.set_details(DetailFeed::new(loader()));
        client.set_fonts(FontFeed::new(loader()));
        client.set_content(ContentFeed::new(loader()));
        client.set_platform(platform);
        if let Some(store) = store {
            client.set_device_store(store);
        }
        let_in(&mut self.server, &mut client, &user(name));
        client.runtime.set_viewport_size([1280.0, 720.0]);
        client.start_scripts(Wanted::ALL).unwrap();
        self.players.push(Shopper {
            client,
            output,
            name,
        });
        self.frames(30);
        self.players.len() - 1
    }

    fn on_computer(&mut self, name: &'static str) -> usize {
        self.join(name, Platform::Desktop, None)
    }

    /// A player on a phone, which is always the same one.
    fn on_android(&mut self, name: &'static str) -> usize {
        let device = self.shop.on_device(name.len() as u32);
        self.join(name, Platform::Android, Some(Box::new(device)))
    }

    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.server.pump_steps(1);
            for one in &mut self.players {
                step(&mut one.client);
                one.client.frame(0, 0.0).unwrap();
            }
        }
    }

    /// Plays on until something is so: the providers are asked on threads of their own.
    fn until(&mut self, what: &str, so: impl Fn(&Mall) -> bool) {
        for _ in 0..3000 {
            if so(self) {
                return;
            }
            self.frames(5);
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("never: {what}; {:?}", texts(&self.said));
    }

    fn shown(&self, who: usize) -> Option<ShopPrompt> {
        self.players[who].client.runtime.shop_prompt()
    }

    fn state(&self, who: usize) -> ShopState {
        self.shown(who).expect("a prompt").state
    }

    /// What a player is told who cannot buy, or not any more.
    fn words(&self, who: usize) -> String {
        match self.state(who) {
            ShopState::Told(why) | ShopState::Ended(why) => why,
            other => panic!("{other:?}"),
        }
    }

    /// Has a player's own script ask them to buy something.
    fn prompt(&mut self, who: usize, call: &str, id: u64) -> ShopPrompt {
        let source =
            format!("game:GetService('MarketplaceService'):{call}(game.Players.LocalPlayer, {id})");
        self.players[who].client.runtime.run_source("asks", &source);
        self.until("there is a prompt", |mall| {
            let shown = mall.shown(who);
            shown.is_some_and(|shown| shown.state != ShopState::Pricing)
        });
        self.shown(who).unwrap()
    }

    fn prompt_product(&mut self, who: usize, id: u64) -> ShopPrompt {
        self.prompt(who, "PromptProductPurchase", id)
    }

    /// Asks a player to buy something, who presses Buy. How the store's screen ends is as the
    /// shop was told.
    fn buy(&mut self, who: usize, id: u64) {
        let shown = self.prompt_product(who, id);
        assert_eq!(shown.state, ShopState::Offered);
        self.players[who].client.runtime.shop_buy();
    }

    fn close(&mut self, who: usize) {
        self.players[who].client.runtime.shop_close();
        self.frames(20);
    }

    /// The name of PayPal's order on the page that opens for a player.
    fn page(&mut self, who: usize) -> String {
        self.until("there is a page", |mall| {
            mall.state(who) == ShopState::Paying
        });
        let page = self.players[who].client.take_shop_page().expect("a page");
        let (_, order) = page.split_once("token=").expect("PayPal's page");
        order.to_owned()
    }

    fn label(&self, who: usize, name: &str) -> String {
        let one = &self.players[who];
        let model = one.client.runtime.model().borrow();
        let path = format!("Players.{}.PlayerGui.Purchases.{name}", one.name);
        let id = find(&model, &path).unwrap_or_else(|| panic!("there is no {path}"));
        model.read(id).text("Text").unwrap_or_default().to_string()
    }

    fn has_coins(&self, who: usize, coins: u32) -> bool {
        self.label(who, "Coins") == format!("Coins: {coins}")
    }

    fn said(&self, words: &str) -> usize {
        let said = texts(&self.said);
        said.iter().filter(|line| line.contains(words)).count()
    }
}

fn user(name: &str) -> User {
    User {
        name: name.to_owned(),
        display_name: name.to_owned(),
        user_id: name.bytes().fold(7, |id, byte| id * 31 + i64::from(byte)),
    }
}

fn open([pages, store]: [bool; 2], paypal: &StandIn, shop: &Shop) -> Box<dyn Checkout> {
    let page = placewright_payments::provider("paypal").unwrap();
    let mut each: Vec<(&'static dyn Provider, Settings)> = Vec::new();
    if pages {
        each.push((page, stand_in::settings()));
    }
    if store {
        each.push((&FakeStore, fake_store::settings()));
    }
    let cashier = Till::new(each).open(|one| match one.name() {
        "paypal" => Box::new(paypal.clone()),
        _ => Box::new(shop.clone()),
    });
    Box::new(cashier.unwrap())
}

fn start(
    network: &LoopbackNetwork,
    pack: &MemoryFetch,
    store: &Shared,
    checkout: Box<dyn Checkout>,
) -> (GameServer, Output) {
    let listener = Box::new(network.listen("game").unwrap());
    let (mut server, said) = serve(places::load(PLACE_FILE), listener, door());
    server.runtime().set_stores(Stores {
        data: Box::new(store.clone()),
        ..stores()
    });
    server.runtime().set_checkout(checkout);
    let loader = Loader::new(Box::new(pack.clone()), Location::Folder("pack".into()));
    server.set_details(DetailFeed::new(loader));
    (server, said)
}

/// A device whose player says what they like in the store's name.
#[derive(Clone, Default)]
struct Cheat {
    says: Rc<RefCell<Vec<StoreSaid>>>,
    asked: Rc<RefCell<Vec<StoreSale>>>,
}

impl Cheat {
    fn hands(&self, order: &str, token: &str) {
        self.says.borrow_mut().push(StoreSaid::Purchase {
            order: order.to_owned(),
            token: token.to_owned(),
        });
    }

    /// The order the server last had the store sell for.
    fn order(&self) -> Option<String> {
        self.asked.borrow().last().map(|sale| sale.order.clone())
    }
}

impl DeviceStore for Cheat {
    fn price(&mut self, product: &str, _: bool) {
        self.says.borrow_mut().push(StoreSaid::Price {
            product: product.to_owned(),
            price: Some("free".to_owned()),
        });
    }

    fn buy(&mut self, sale: &StoreSale) {
        self.asked.borrow_mut().push(sale.clone());
    }

    fn unfinished(&mut self) {}

    fn finish(&mut self, _: &str, _: &str) {}

    fn poll(&mut self) -> Vec<StoreSaid> {
        self.says.take()
    }
}

// ----- The table in `.claude/docs/android.md`, a row each -----

#[test]
fn with_both_providers_each_player_pays_through_the_one_of_their_platform() {
    let mut mall = Mall::new([true, true]);
    let ada = mall.on_computer("Ada");
    let bob = mall.join("Bobby", Platform::Browser, None);
    let eve = mall.on_android("Evelyn");

    let shown = mall.prompt_product(ada, COINS);
    assert_eq!((&*shown.price, shown.in_store), ("$3.00", false));
    let shown = mall.prompt_product(bob, CHEST);
    assert_eq!((&*shown.price, shown.in_store), ("$1.50", false));
    // The store's own price, in the player's currency.
    let shown = mall.prompt_product(eve, COINS);
    assert_eq!((&*shown.price, shown.in_store), ("3,49 €", true));
    let message = {
        let model = mall.players[eve].client.runtime.model().borrow();
        let panel = find(&model, &format!("{PANEL}.Message")).expect("a panel");
        model.read(panel).text("Text").unwrap().to_string()
    };
    assert!(message.contains("store of this device"), "{message}");

    for who in [ada, eve] {
        mall.players[who].client.runtime.shop_buy();
    }
    mall.shop.goes(Goes::Bought);
    let order = mall.page(ada);
    mall.until("the store sold it", |mall| mall.has_coins(eve, 100));
    assert_eq!(mall.state(eve), ShopState::Bought);
    assert!(mall.players[eve].client.take_shop_page().is_none());
    assert!(mall.has_coins(ada, 0), "what one bought is not another's");
    mall.paypal.approve(&order);
    mall.until("PayPal's is given", |mall| mall.has_coins(ada, 100));
    mall.frames(A_WHILE);
    assert!(mall.has_coins(eve, 100) && mall.has_coins(ada, 100));
    assert_eq!((mall.paypal.captures(), mall.shop.finished()), (1, 1));
    // The store was told nothing of who buys.
    let sales = mall.shop.sales();
    assert_eq!((sales.len(), &*sales[0].product), (1, "product_3754210372"));
    let told = user("Evelyn").user_id.to_string();
    assert!(!sales[0].account.contains(&told) && !sales[0].order.contains(&told));
}

#[test]
fn with_pages_alone_nothing_can_be_bought_on_android() {
    let mut mall = Mall::new([true, false]);
    let ada = mall.on_computer("Ada");
    let bob = mall.join("Bobby", Platform::Browser, None);
    let eve = mall.on_android("Evelyn");
    assert_eq!(mall.prompt_product(ada, COINS).state, ShopState::Offered);
    assert_eq!(mall.prompt_product(bob, COINS).state, ShopState::Offered);
    mall.prompt_product(eve, COINS);
    let why = "Nothing can be bought in this game on Android.";
    assert_eq!(mall.words(eve), why);
    // Neither does anything come of wanting it all the same.
    mall.players[eve].client.runtime.shop_buy();
    mall.frames(A_WHILE);
    assert_eq!(mall.words(eve), why);
    assert!(mall.paypal.asked().is_empty() && mall.shop.sales().is_empty());
    assert!(mall.has_coins(eve, 0));
}

#[test]
fn with_the_store_alone_nothing_can_be_bought_elsewhere() {
    let mut mall = Mall::new([false, true]);
    let ada = mall.on_computer("Ada");
    let bob = mall.join("Bobby", Platform::Browser, None);
    let eve = mall.on_android("Evelyn");
    mall.prompt_product(ada, COINS);
    let why = mall.words(ada);
    assert_eq!(why, "Nothing can be bought in this game on a computer.");
    mall.prompt_product(bob, COINS);
    let why = mall.words(bob);
    assert_eq!(why, "Nothing can be bought in this game in a browser.");
    mall.shop.goes(Goes::Bought);
    mall.buy(eve, COINS);
    mall.until("the store sold it", |mall| mall.has_coins(eve, 100));
    assert!(mall.has_coins(ada, 0) && mall.has_coins(bob, 0));
}

#[test]
fn a_pass_bought_on_one_platform_is_owned_on_the_others() {
    let mut mall = Mall::new([true, true]);
    let eve = mall.on_android("Evelyn");
    let shown = mall.prompt(eve, "PromptGamePassPurchase", VIP);
    assert_eq!(shown.price, "13,99 €");
    mall.shop.goes(Goes::Bought);
    mall.players[eve].client.runtime.shop_buy();
    let owned = "Gold: not owned, Vip: owned";
    mall.until("it is owned", |mall| mall.label(eve, "Passes") == owned);
    mall.restart();
    let eve = mall.on_computer("Evelyn");
    assert_eq!(mall.label(eve, "Passes"), owned);
    mall.prompt(eve, "PromptGamePassPurchase", VIP);
    assert!(mall.words(eve).contains("already own"));
}

// ----- What stops in between -----

#[test]
fn what_was_bought_as_the_server_stopped_is_given_once_by_the_next() {
    let mut mall = Mall::new([true, true]);
    let eve = mall.on_android("Evelyn");
    mall.shop.goes(Goes::Bought);
    // The purchase is finished with the store, and the server stops before it has heard so.
    // From then on the device no longer knows of it: the order does.
    mall.shop.lose_next_finish();
    mall.buy(eve, COINS);
    mall.until("it is finished", |mall| mall.shop.finished() == 1);
    assert!(mall.has_coins(eve, 0));
    mall.restart();
    let eve = mall.on_computer("Evelyn");
    mall.until("it is given", |mall| mall.has_coins(eve, 100));
    mall.frames(A_WHILE);
    mall.restart();
    let eve = mall.on_android("Evelyn");
    mall.frames(A_WHILE);
    assert!(mall.has_coins(eve, 100));
    assert_eq!(mall.shop.finished(), 1);
}

#[test]
fn what_the_device_could_not_hand_in_it_hands_in_the_next_time() {
    let mut mall = Mall::new([true, true]);
    let eve = mall.on_android("Evelyn");
    mall.buy(eve, COINS);
    mall.until("the store's screen is open", |mall| {
        mall.state(eve) == ShopState::Paying
    });
    // The server stops while the player pays in the store.
    let sale = mall.shop.sales().remove(0);
    mall.restart();
    mall.shop.sell("Evelyn".len() as u32, &sale);
    let eve = mall.on_android("Evelyn");
    mall.until("it is given", |mall| mall.has_coins(eve, 100));
    mall.frames(A_WHILE);
    assert!(mall.has_coins(eve, 100));
    assert_eq!(mall.shop.finished(), 1);
}

#[test]
fn a_store_that_cannot_be_asked_holds_the_purchase_up_and_loses_nothing() {
    let mut mall = Mall::new([true, true]);
    let eve = mall.on_android("Evelyn");
    mall.shop.goes(Goes::Bought);
    mall.shop.break_down(true);
    mall.buy(eve, COINS);
    mall.until("it is asked after", |mall| mall.shop.asked() > 1);
    // Nor does a server that has no settings for it: the order waits for one that has.
    mall.has = [true, false];
    mall.restart();
    let eve = mall.on_android("Evelyn");
    mall.until("that is said", |mall| mall.said("no settings for") > 0);
    assert!(mall.has_coins(eve, 0));
    mall.shop.break_down(false);
    mall.has = [true, true];
    mall.restart();
    let eve = mall.on_android("Evelyn");
    mall.until("it is given", |mall| mall.has_coins(eve, 100));
}

#[test]
fn a_purchase_that_is_paid_later_is_given_when_it_is() {
    for in_game in [true, false] {
        let mut mall = Mall::new([true, true]);
        let mut eve = mall.on_android("Evelyn");
        mall.shop.goes(Goes::Pending);
        mall.buy(eve, COINS);
        mall.until("the player is told", |mall| {
            matches!(mall.state(eve), ShopState::Ended(_))
        });
        assert!(mall.words(eve).contains("on its way"));
        mall.close(eve);
        mall.frames(3 * A_WHILE);
        assert!(mall.has_coins(eve, 0));
        if in_game {
            // The player can go on buying meanwhile.
            mall.shop.goes(Goes::Bought);
            mall.buy(eve, CHEST);
            mall.until("the other is heard of", |mall| {
                mall.label(eve, "Chest").contains("not given yet")
            });
            mall.shop.settle("TOKEN1", true);
        } else {
            mall.restart();
            mall.shop.settle("TOKEN1", true);
            eve = mall.on_android("Evelyn");
        }
        let coins = if in_game { 125 } else { 100 };
        mall.until("it is given", |mall| mall.has_coins(eve, coins));
        mall.frames(A_WHILE);
        assert!(mall.has_coins(eve, coins));
    }
}

#[test]
fn a_payment_that_never_comes_gives_nothing_and_is_forgotten() {
    let mut mall = Mall::new([true, true]);
    let eve = mall.on_android("Evelyn");
    mall.shop.goes(Goes::Pending);
    mall.buy(eve, COINS);
    mall.until("the player is told", |mall| {
        matches!(mall.state(eve), ShopState::Ended(_))
    });
    mall.restart();
    mall.shop.settle("TOKEN1", false);
    let eve = mall.on_android("Evelyn");
    mall.until("it is over", |mall| mall.said("is not paid") == 1);
    // That is said before the order is removed, and a server stopped in between asks again.
    mall.until("it is no longer kept", |mall| {
        mall.store.stages().is_empty()
    });
    mall.restart();
    let asked = mall.shop.asked();
    mall.on_android("Evelyn");
    mall.frames(A_WHILE);
    assert_eq!(mall.shop.asked(), asked);
    assert!(mall.has_coins(eve, 0));
}

#[test]
fn a_store_closed_with_nothing_bought_leaves_nothing_behind() {
    let mut mall = Mall::new([true, true]);
    let eve = mall.on_android("Evelyn");
    mall.shop.goes(Goes::Closed);
    // More often than a player may have orders that are not paid.
    for _ in 0..25 {
        mall.buy(eve, COINS);
        mall.until("the prompt is gone", |mall| mall.shown(eve).is_none());
        mall.frames(10);
    }
    let finished = "client: PromptProductPurchaseFinished";
    let heard = texts(&mall.players[eve].output);
    let heard: Vec<_> = heard
        .iter()
        .filter(|line| line.contains(finished))
        .collect();
    assert_eq!(heard.len(), 25);
    assert!(heard.iter().all(|line| line.ends_with("false")));
    mall.shop.goes(Goes::Failed);
    mall.buy(eve, COINS);
    mall.until("it is said", |mall| {
        matches!(mall.state(eve), ShopState::Told(_))
    });
    assert!(mall.words(eve).contains("could not sell this"));
    mall.close(eve);
    assert_eq!(mall.shop.asked(), 0, "there was nothing to ask after");

    // One the store does not know is not for sale.
    mall.shop = Shop::default();
    mall.restart();
    let eve = mall.on_android("Evelyn");
    mall.prompt_product(eve, COINS);
    assert_eq!(mall.words(eve), "This item is not for sale.");
}

// ----- Clients that cheat -----

#[test]
fn a_token_of_another_purchase_gives_nothing() {
    let mut mall = Mall::new([true, true]);
    let eve = mall.on_android("Evelyn");
    let cheat = Cheat::default();
    let mal = mall.join("Mal", Platform::Android, Some(Box::new(cheat.clone())));

    // Evelyn has paid, and the store is slow: the token is good and not used yet.
    mall.buy(eve, COINS);
    mall.until("the store's screen is open", |mall| {
        mall.state(eve) == ShopState::Paying
    });
    let sale = mall.shop.sales().remove(0);
    let stolen = mall.shop.sell("Evelyn".len() as u32, &sale);

    // For an order of the thief's own, for Evelyn's order, for none, and made up.
    mall.buy(mal, COINS);
    mall.until("the thief has an order", |_| cheat.order().is_some());
    let own = cheat.order().unwrap();
    cheat.hands(&sale.order, &stolen);
    cheat.hands("0", &stolen);
    cheat.hands("../../1", &stolen);
    cheat.hands(&own, &stolen);
    mall.until("it is refused", |mall| mall.said("is refused") == 1);
    assert!(mall.words(mal).contains("You have not been charged"));
    cheat.hands(&own, "made-up");
    mall.until("it is refused", |mall| mall.said("is refused") == 2);
    mall.frames(A_WHILE);
    assert!(mall.has_coins(mal, 0) && mall.has_coins(eve, 0));
    assert_eq!(mall.shop.finished(), 0, "another's purchase is not used up");

    // It is still good for whose it is.
    mall.restart();
    let eve = mall.on_android("Evelyn");
    mall.until("it is given", |mall| mall.has_coins(eve, 100));

    // And once used, it is good for no other order, of theirs or of anyone's.
    let cheat = Cheat::default();
    mall.restart();
    let eve = mall.join("Evelyn", Platform::Android, Some(Box::new(cheat.clone())));
    cheat.hands(&sale.order, &stolen);
    mall.frames(A_WHILE);
    mall.buy(eve, COINS);
    mall.until("there is another order", |_| cheat.order().is_some());
    cheat.hands(&cheat.order().unwrap(), &stolen);
    mall.until("it is refused", |mall| mall.said("is refused") == 1);
    mall.frames(A_WHILE);
    assert!(mall.has_coins(eve, 100));
    assert_eq!(mall.shop.finished(), 1);

    // The order still waits for its own, which is then taken.
    let own = cheat.asked.borrow().last().cloned().unwrap();
    let token = mall.shop.sell(0, &own);
    cheat.hands(&own.order, &token);
    mall.until("its own is", |mall| mall.has_coins(eve, 200));
}

#[test]
fn a_client_that_hands_in_rubbish_is_soon_not_listened_to() {
    let mut mall = Mall::new([true, true]);
    let cheat = Cheat::default();
    let mal = mall.join("Mal", Platform::Android, Some(Box::new(cheat.clone())));
    mall.buy(mal, COINS);
    mall.until("there is an order", |_| cheat.order().is_some());
    let own = cheat.order().unwrap();
    for at in 0..40 {
        cheat.hands(&own, &format!("RUBBISH{at}"));
        mall.frames(A_WHILE / 4);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        (1..=10).contains(&mall.shop.asked()),
        "{}",
        mall.shop.asked()
    );
    assert!(mall.has_coins(mal, 0));
}

#[test]
fn a_client_that_lies_of_its_platform_is_shown_another_way_and_given_nothing() {
    let mut mall = Mall::new([true, true]);
    // A phone that says it is a computer pays on a page, or not at all.
    let device = mall.shop.on_device(6);
    let eve = mall.join("Evelyn", Platform::Desktop, Some(Box::new(device)));
    mall.shop.goes(Goes::Bought);
    mall.buy(eve, COINS);
    let order = mall.page(eve);
    mall.frames(A_WHILE);
    assert!(mall.has_coins(eve, 0) && mall.shop.sales().is_empty());
    mall.paypal.approve(&order);
    mall.until("it is given", |mall| mall.has_coins(eve, 100));

    // A computer that says it is a phone has no store to buy through.
    let ada = mall.join("Ada", Platform::Android, None);
    mall.prompt_product(ada, COINS);
    assert_eq!(mall.words(ada), "Nothing can be bought on this device.");

    // One that hands in a token for an order that is paid on a page is not heard.
    let cheat = Cheat::default();
    let mal = mall.join("Mal", Platform::Browser, Some(Box::new(cheat.clone())));
    mall.buy(mal, COINS);
    mall.page(mal);
    let asked = mall.shop.asked();
    let keys = {
        let made = mall.paypal.asked();
        let made = made.iter().rev().find(|one| one.body.contains("custom_id"));
        let order: serde_json::Value = serde_json::from_str(&made.unwrap().body).unwrap();
        let id = order["purchase_units"][0]["custom_id"].as_str().unwrap();
        id.rsplit('/').next().unwrap().to_owned()
    };
    cheat.hands(&keys, "TOKEN1");
    mall.frames(2 * A_WHILE);
    assert!(mall.has_coins(mal, 0) && mall.shop.asked() == asked);
}
