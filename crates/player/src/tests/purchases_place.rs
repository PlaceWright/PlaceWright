//! The place in `fixtures/places/18-purchases`, played by a player who buys what it sells:
//! through PayPal, whose servers are played by a stand-in, and as a place played from its
//! file has it, where nothing is charged.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use placewright_pack::image::Effort;
use placewright_pack::{ids, Kind, Loader, Location, MemoryFetch, Sides};
use placewright_payments::relay::stand_in as relays;
use placewright_payments::stand_in::{self, StandIn};
use placewright_payments::{Practice, Sales, Till};
use placewright_roles::{
    pass_key, Checkout, DataError, DataRequest, DataResult, DataStore, DeviceStore, Goods,
    ListOrders, ListSales, Outcome, Platform, RequestId, Sale, Stage, LEDGER, SALES, SUBSCRIPTIONS,
};
use placewright_simulation::details::DetailFeed;

use super::*;
use crate::client::{ContentFeed, FontFeed};

pub(super) const PLACE_FILE: &str = "18-purchases/Purchases.rbxlx";
pub(super) const PANEL: &str = "CoreGui.Purchase.Panel";

/// One data store with a handle for each who uses it, as the servers of a game each have.
#[derive(Clone)]
pub(super) struct Shared {
    store: Rc<RefCell<MemoryDataStore>>,
    replies: Vec<(RequestId, DataResult)>,
    /// What it fails at, as a database that is away for a while.
    fails: Rc<Cell<Option<Fails>>>,
    /// How often subscriptions were listed.
    lists: Rc<Cell<usize>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Fails {
    WritingSales,
    RemovingOrders,
    /// Any change to a subscription after so many.
    ChangingSubscriptions(u32),
    ListingSubscriptions,
}

impl Shared {
    pub(super) fn new() -> Shared {
        Shared {
            store: Rc::new(RefCell::new(MemoryDataStore::new())),
            replies: Vec::new(),
            fails: Rc::default(),
            lists: Rc::default(),
        }
    }

    /// Lets so many changes to subscriptions through, and no more.
    pub(super) fn end_after(&self, changes: Option<u32>) {
        self.fails.set(changes.map(Fails::ChangingSubscriptions));
    }

    /// How many more [`end_after`](Self::end_after) lets through.
    pub(super) fn changes_left(&self) -> u32 {
        match self.fails.get() {
            Some(Fails::ChangingSubscriptions(left)) => left,
            _ => u32::MAX,
        }
    }

    /// Has the lists of subscriptions fail, or no longer.
    pub(super) fn fail_lists(&self, fails: bool) {
        self.fails.set(fails.then_some(Fails::ListingSubscriptions));
    }

    /// How often subscriptions were listed so far.
    pub(super) fn lists(&self) -> usize {
        self.lists.get()
    }

    pub(super) fn ask(&self, request: DataRequest) -> DataResult {
        let mut store = self.store.borrow_mut();
        store.request(request);
        store.poll().pop().unwrap().1
    }

    /// The history of the game's sales, the newest first.
    pub(super) fn sales(&self) -> Vec<Sale> {
        let list = ListSales {
            game: GAME,
            user: None,
            from_ms: None,
            until_ms: None,
            after: None,
            limit: 100,
            now_ms: NOW,
        };
        list.read(self.ask(list.request()).unwrap())
    }

    /// How far each order that is still kept has come.
    pub(super) fn stages(&self) -> Vec<Stage> {
        let list = ListOrders {
            game: GAME,
            user: None,
            after: None,
            limit: 100,
            now_ms: NOW,
        };
        let orders = list.read(self.ask(list.request()).unwrap()).into_iter();
        orders.map(|(_, order)| order.stage()).collect()
    }
}

impl DataStore for Shared {
    fn request(&mut self, request: DataRequest) -> RequestId {
        let fails = match &request {
            DataRequest::WriteIf { key, .. } if key.store == SALES => Some(Fails::WritingSales),
            DataRequest::Remove { key, .. } if key.store == LEDGER => Some(Fails::RemovingOrders),
            DataRequest::WriteIf { key, .. } if key.store == SUBSCRIPTIONS => {
                match self.fails.get() {
                    Some(Fails::ChangingSubscriptions(left @ 1..)) => {
                        self.fails.set(Some(Fails::ChangingSubscriptions(left - 1)));
                        None
                    }
                    _ => Some(Fails::ChangingSubscriptions(0)),
                }
            }
            DataRequest::SortedEntries(list) if list.store == SUBSCRIPTIONS => {
                self.lists.set(self.lists.get() + 1);
                Some(Fails::ListingSubscriptions)
            }
            _ => None,
        };
        let mut store = self.store.borrow_mut();
        if fails.is_some() && fails == self.fails.get() {
            // Another request, for an id of its own.
            let id = store.request(DataRequest::Get(pass_key(GAME, 0, 0)));
            store.poll();
            let failed = DataError::Failed("it is away".to_owned());
            self.replies.push((id, Err(failed)));
            return id;
        }
        let id = store.request(request);
        self.replies.extend(store.poll());
        id
    }

    fn poll(&mut self) -> Vec<(RequestId, DataResult)> {
        std::mem::take(&mut self.replies)
    }
}

/// What the place's project file says it sells, as a pack holds it.
pub(super) fn pack() -> MemoryFetch {
    pack_with(|_| {})
}

/// The same, with the list changed.
pub(super) fn pack_with(change: impl FnOnce(&mut Sales)) -> MemoryFetch {
    let file = places::path(PLACE_FILE).with_file_name("placewright.toml");
    let document: toml_edit::DocumentMut = std::fs::read_to_string(file).unwrap().parse().unwrap();
    let mut sales = Sales::read(document["purchases"].as_table_like().unwrap());
    change(&mut sales);
    let details: serde_json::Map<_, _> = sales
        .details()
        .into_iter()
        .map(|(part, said)| (part.to_owned(), said))
        .collect();
    let mut pack = placewright_assets::content::engine_with(Effort::Quick).unwrap();
    let details = serde_json::to_vec(&details).unwrap();
    pack.add(ids::DETAILS, Kind::Details, details);
    let pack = pack.build("test", Sides::BOTH).unwrap();
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("pack", pack.folder());
    fetch
}

/// A server on the place whose data are in `store`, with a player in it.
fn playing(pack: &MemoryFetch, store: &Shared, checkout: Box<dyn Checkout>) -> Pair {
    playing_on(pack, store, checkout, None)
}

/// As [`playing`], on a phone that has this store.
pub(super) fn playing_on(
    pack: &MemoryFetch,
    store: &Shared,
    checkout: Box<dyn Checkout>,
    phone: Option<Box<dyn DeviceStore>>,
) -> Pair {
    // A provider has a clock of its own, which is the machine's.
    let clock = || {
        let now = std::time::SystemTime::UNIX_EPOCH.elapsed();
        now.unwrap().as_millis() as u64
    };
    playing_as(pack, store, checkout, phone, Box::new(clock), &user())
}

/// As [`playing_on`], with this clock and this player.
pub(super) fn playing_as(
    pack: &MemoryFetch,
    store: &Shared,
    checkout: impl Into<Option<Box<dyn Checkout>>>,
    phone: Option<Box<dyn DeviceStore>>,
    clock: Box<dyn Fn() -> u64>,
    user: &User,
) -> Pair {
    let loader = || Loader::new(Box::new(pack.clone()), Location::Folder("pack".into()));
    let mut pair = Pair::on(places::load(PLACE_FILE));
    pair.server.runtime().set_stores(Stores {
        data: Box::new(store.clone()),
        unix_ms: clock,
        ..stores()
    });
    if let Some(checkout) = checkout.into() {
        pair.server.runtime().set_checkout(checkout);
    }
    pair.server.set_details(DetailFeed::new(loader()));
    pair.client.set_details(DetailFeed::new(loader()));
    pair.client.set_fonts(FontFeed::new(loader()));
    pair.client.set_content(ContentFeed::new(loader()));
    if let Some(phone) = phone {
        pair.client.set_platform(Platform::Android);
        pair.client.set_device_store(phone);
    }
    pair.join_as(user);
    pair.client.runtime.set_viewport_size([1280.0, 720.0]);
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.fed_frames(30);
    pair
}

pub(super) fn text(pair: &Pair, path: &str) -> String {
    let model = pair.client.runtime.model().borrow();
    let id = find(&model, path).unwrap_or_else(|| panic!("there is no {path}"));
    model.read(id).text("Text").unwrap_or_default().to_string()
}

/// The path of the place's own screen, which is the player's.
pub(super) fn screen(pair: &Pair) -> String {
    let player = pair.client.local_player().unwrap();
    let name = pair
        .client
        .runtime
        .model()
        .borrow()
        .read(player)
        .text("Name");
    format!("Players.{}.PlayerGui.Purchases", name.unwrap())
}

pub(super) fn label(pair: &Pair, name: &str) -> String {
    text(pair, &format!("{}.{name}", screen(pair)))
}

pub(super) fn is_open(pair: &Pair) -> bool {
    find(&pair.client.runtime.model().borrow(), PANEL).is_some()
}

/// Presses one of the place's buttons, and gives what the panel then says.
pub(super) fn prompt(pair: &mut Pair, button: &str) -> [String; 3] {
    pair.click(&format!("{}.List.{button}", screen(pair)));
    pair.fed_frames(20);
    // The server may have to ask somebody first.
    until(pair, "the panel says something", |pair| {
        is_open(pair) && message(pair) != "One moment..."
    });
    ["Item", "Price", "Message"].map(|name| text(pair, &format!("{PANEL}.{name}")))
}

pub(super) fn press(pair: &mut Pair, button: &str) {
    until(pair, button, |pair| {
        let model = pair.client.runtime.model().borrow();
        find(&model, &format!("{PANEL}.{button}")).is_some()
    });
    pair.click(&format!("{PANEL}.{button}"));
    pair.fed_frames(20);
}

/// The game's own way to `paypal`, as every server of it opens one.
pub(super) fn till(paypal: &StandIn) -> Box<dyn Checkout> {
    let provider = placewright_payments::provider("paypal").unwrap();
    let till = Till::new(vec![(provider, stand_in::settings())]);
    Box::new(till.open(|_| Box::new(paypal.clone())).unwrap())
}

/// Plays on until something is so. The provider is asked on a thread of its own, so it is
/// given time to answer. What is shown by then is laid out, so that it can be pressed.
pub(super) fn until(pair: &mut Pair, what: &str, so: impl Fn(&Pair) -> bool) {
    for _ in 0..3000 {
        if so(pair) {
            // A panel is laid out in the frame after the one that puts it there.
            pair.fed_frames(1);
            return;
        }
        pair.fed_frames(5);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("never: {what}; {:?}", pair.server_printed());
}

/// Presses Buy, and gives PayPal's name for the order on the page that opens.
fn go_to_pay(pair: &mut Pair) -> String {
    press(pair, "Buy");
    until(pair, "the page to pay on is there", |pair| {
        message(pair).contains("Pay on the page")
    });
    let page = pair.client.take_shop_page().expect("a page to pay on");
    let start = "https://www.sandbox.paypal.com/checkoutnow?token=";
    page.strip_prefix(start).expect(&page).to_owned()
}

pub(super) fn message(pair: &Pair) -> String {
    text(pair, &format!("{PANEL}.Message"))
}

pub(super) fn has_coins(coins: u32) -> impl Fn(&Pair) -> bool {
    move |pair| label(pair, "Coins") == format!("Coins: {coins}")
}

/// Long enough for the server to look at its orders again.
pub(super) const A_WHILE: usize = 400;

#[test]
fn a_product_is_given_once_the_player_agreed_and_the_money_is_taken() {
    let (pack, store, paypal) = (pack(), Shared::new(), StandIn::default());
    let mut pair = playing(&pack, &store, till(&paypal));
    pair.client
        .runtime
        .set_shop_back(Some("http://127.0.0.1:5000/signed-in".to_owned()));
    assert_eq!(label(&pair, "Coins"), "Coins: 0");

    let [item, price, says] = prompt(&mut pair, "BuyCoins");
    assert_eq!((&*item, &*price), ("100 coins", "$3.00"));
    assert!(!says.contains("test purchase"), "{says}");
    assert!(paypal.asked().is_empty(), "nothing is bought yet");

    // Closed without buying.
    press(&mut pair, "Close");
    assert!(!is_open(&pair));
    let finished = "client: PromptProductPurchaseFinished 42 3754210372";
    assert_eq!(
        lines_of(&pair.printed(), &["client:"]),
        [format!("{finished} false")]
    );
    pair.output.borrow_mut().clear();

    prompt(&mut pair, "BuyCoins");
    let order = go_to_pay(&mut pair);
    let asked = paypal.asked();
    let made = asked
        .iter()
        .find(|one| one.address.ends_with("/v2/checkout/orders"));
    let made = &made.unwrap().body;
    assert!(
        made.contains("3.00") && made.contains("http://127.0.0.1:5000/signed-in"),
        "{made}"
    );
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Coins"), "Coins: 0", "nobody has paid");
    assert_eq!(paypal.captures(), 0);

    paypal.approve(&order);
    until(&mut pair, "the coins are given", has_coins(100));
    assert_eq!(paypal.captures(), 1);
    press(&mut pair, "Close");
    assert_eq!(
        lines_of(&pair.printed(), &["client:"]),
        [format!("{finished} true")]
    );
    // Nothing more comes of it, here or on the next server.
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Coins"), "Coins: 100");
    drop(pair);
    let asked = paypal.asked().len();
    let mut pair = playing(&pack, &store, till(&paypal));
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Coins"), "Coins: 100");
    assert_eq!(paypal.asked().len(), asked, "a given order is asked after");

    // It is in the history, once.
    let sales = store.sales();
    let [sale] = &sales[..] else {
        panic!("{sales:?}");
    };
    assert_eq!((sale.id.user, sale.item), (42, 3754210372));
    assert_eq!(
        (sale.goods, sale.name.as_deref()),
        (Goods::Product, Some("100 coins"))
    );
    assert_eq!(
        (sale.robux, sale.amount.unwrap().to_string()),
        (300, "$3.00".to_owned())
    );
    assert_eq!(sale.through, "paypal");
    assert_eq!(sale.payment.as_ref(), Some(&order));
    assert!(sale.receipt.is_some());
    assert_eq!(sale.outcome, Outcome::Given);
    assert_eq!(store.stages(), []);
}

#[test]
fn a_sale_is_in_the_history_once_wherever_the_server_stops() {
    for fails in [Fails::WritingSales, Fails::RemovingOrders] {
        let (pack, store, paypal) = (pack(), Shared::new(), StandIn::default());
        let mut pair = playing(&pack, &store, till(&paypal));
        prompt(&mut pair, "BuyVip");
        let order = go_to_pay(&mut pair);
        assert_eq!(store.stages(), [Stage::Begun]);
        paypal.approve(&order);
        store.fails.set(Some(fails));
        let owned = "Gold: not owned, Vip: owned";
        until(&mut pair, "it is owned", |pair| {
            label(pair, "Passes") == owned
        });
        pair.fed_frames(A_WHILE);
        // The order is kept until its line is written.
        assert_eq!(store.stages(), [Stage::Paid]);
        let lines = usize::from(fails == Fails::RemovingOrders);
        assert_eq!(store.sales().len(), lines);
        drop(pair);
        store.fails.set(None);
        let mut pair = playing(&pack, &store, till(&paypal));
        pair.fed_frames(A_WHILE);
        assert_eq!(store.stages(), []);
        let sales = store.sales();
        assert_eq!(sales.len(), 1);
        assert_eq!(
            (sales[0].goods, &sales[0].outcome),
            (Goods::Pass, &Outcome::Given)
        );
        assert_eq!(paypal.captures(), 1);
    }
}

#[test]
fn a_server_that_stops_before_the_money_is_taken_leaves_it_to_the_next() {
    let (pack, store, paypal) = (pack(), Shared::new(), StandIn::default());
    let mut pair = playing(&pack, &store, till(&paypal));
    prompt(&mut pair, "BuyCoins");
    let order = go_to_pay(&mut pair);
    // The player agrees as the server stops.
    drop(pair);
    paypal.approve(&order);
    assert_eq!(paypal.captures(), 0);

    // The next takes the money, and stops before it has heard so.
    paypal.lose_next_capture();
    let mut pair = playing(&pack, &store, till(&paypal));
    until(&mut pair, "the money is taken", |_| paypal.captures() == 1);
    assert_eq!(label(&pair, "Coins"), "Coins: 0");
    drop(pair);

    let mut pair = playing(&pack, &store, till(&paypal));
    until(&mut pair, "the coins are given", has_coins(100));
    pair.fed_frames(A_WHILE);
    drop(pair);
    let mut pair = playing(&pack, &store, till(&paypal));
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Coins"), "Coins: 100");
    assert_eq!(paypal.captures(), 1);
}

#[test]
fn a_payment_that_is_declined_gives_nothing_and_ends_the_prompt() {
    for says in ["INSTRUMENT_DECLINED", "DECLINED"] {
        let (pack, store, paypal) = (pack(), Shared::new(), StandIn::default());
        paypal.answer_captures(says);
        let mut pair = playing(&pack, &store, till(&paypal));
        prompt(&mut pair, "BuyCoins");
        let order = go_to_pay(&mut pair);
        paypal.approve(&order);
        until(&mut pair, "the player is told", |pair| {
            message(pair).contains("did not go through")
        });
        let finished = "client: PromptProductPurchaseFinished 42 3754210372 false";
        assert_eq!(lines_of(&pair.printed(), &["client:"]), [finished]);
        press(&mut pair, "Close");
        assert!(!is_open(&pair));
        // It is not kept, so nothing asks after it again.
        let asked = paypal.asked().len();
        pair.fed_frames(3 * A_WHILE);
        assert_eq!(paypal.asked().len(), asked);
        assert_eq!(label(&pair, "Coins"), "Coins: 0");
        let sales = store.sales();
        assert_eq!(sales.len(), 1);
        assert!(matches!(&sales[0].outcome, Outcome::Declined(why) if !why.is_empty()));
    }
}

#[test]
fn a_payment_nobody_agrees_to_ends_the_prompt_and_is_asked_after_ever_less() {
    let (pack, store, paypal) = (pack(), Shared::new(), StandIn::default());
    let mut pair = playing(&pack, &store, till(&paypal));
    prompt(&mut pair, "BuyCoins");
    let order = go_to_pay(&mut pair);
    let before = paypal.asked().len();
    // Twenty minutes, of the server's steps.
    let mut minutes = 0;
    while !message(&pair).contains("You have not paid yet") {
        assert!(minutes < 25, "the prompt never ends");
        for _ in 0..12 {
            pair.server.pump_steps(300);
            pair.fed_frames(2);
        }
        minutes += 1;
    }
    assert!(minutes >= 19, "it ended after {minutes} minutes");
    let finished = "client: PromptProductPurchaseFinished 42 3754210372 false";
    assert_eq!(lines_of(&pair.printed(), &["client:"]), [finished]);
    let asked = paypal.asked().len() - before;
    assert!((5..=150).contains(&asked), "asked {asked} times");
    press(&mut pair, "Close");
    assert!(!is_open(&pair));
    assert_eq!(paypal.captures(), 0);

    // PayPal forgets it, and so does the game.
    paypal.forget(&order);
    drop(pair);
    let mut pair = playing(&pack, &store, till(&paypal));
    pair.fed_frames(A_WHILE);
    let asked = paypal.asked().len();
    drop(pair);
    let mut pair = playing(&pack, &store, till(&paypal));
    pair.fed_frames(A_WHILE);
    assert_eq!(paypal.asked().len(), asked);
    assert_eq!(label(&pair, "Coins"), "Coins: 0");
}

#[test]
fn a_receipt_put_off_comes_again() {
    let (pack, store, paypal) = (pack(), Shared::new(), StandIn::default());
    let mut pair = playing(&pack, &store, till(&paypal));
    assert_eq!(prompt(&mut pair, "BuyChest")[1], "$1.50");
    let order = go_to_pay(&mut pair);
    // Closed while the player pays: it is still theirs.
    press(&mut pair, "Close");
    paypal.approve(&order);
    let put_off = |pair: &Pair| label(pair, "Chest").contains("not given yet");
    until(&mut pair, "the receipt is put off", put_off);
    assert_eq!(label(&pair, "Coins"), "Coins: 0");

    // The player joins again, in another server of the game. That one has not put the
    // receipt off yet, and does; the one after gives it at the next purchase.
    drop(pair);
    let mut pair = playing(&pack, &store, till(&paypal));
    until(&mut pair, "the receipt is put off again", put_off);
    prompt(&mut pair, "BuyCoins");
    let order = go_to_pay(&mut pair);
    paypal.approve(&order);
    until(&mut pair, "both are given", has_coins(125));
    assert!(label(&pair, "Chest").contains("second try"));
    assert_eq!(paypal.captures(), 2);
}

#[test]
fn a_pass_is_owned_from_then_on() {
    let (pack, store, paypal) = (pack(), Shared::new(), StandIn::default());
    let mut pair = playing(&pack, &store, till(&paypal));
    assert_eq!(label(&pair, "Passes"), "Gold: not owned, Vip: not owned");
    let [item, price, _] = prompt(&mut pair, "BuyVip");
    assert_eq!((&*item, &*price), ("VIP", "$12.50"));
    let order = go_to_pay(&mut pair);
    paypal.approve(&order);
    let owned = "Gold: not owned, Vip: owned";
    until(&mut pair, "it is owned", |pair| {
        label(pair, "Passes") == owned
    });
    drop(pair);

    let mut pair = playing(&pack, &store, till(&paypal));
    assert_eq!(label(&pair, "Passes"), owned);
    let [_, _, says] = prompt(&mut pair, "BuyVip");
    assert!(says.contains("already own"), "{says}");
}

#[test]
fn a_client_cannot_give_itself_anything() {
    let (pack, store) = (pack(), Shared::new());
    let mut pair = playing(&pack, &store, till(&StandIn::default()));
    // The most a client's scripts can do is to say it is bought.
    pair.on_client(
        "local Market = game:GetService('MarketplaceService')\n\
         local me = game.Players.LocalPlayer\n\
         pcall(function() Market:SignalPromptProductPurchaseFinished(me.UserId, 3754210372, true) end)\n\
         pcall(function() Market:SignalPromptGamePassPurchaseFinished(me, 2134157908, true) end)",
    );
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Coins"), "Coins: 0");
    assert_eq!(label(&pair, "Passes"), "Gold: not owned, Vip: not owned");
    let finished = lines_of(&pair.server_printed(), &["server:"]);
    assert_eq!(finished, Vec::<String>::new());
}

#[test]
fn what_it_costs_is_told_and_what_has_no_price_is_not_sold() {
    let (pack, store) = (pack(), Shared::new());
    let mut pair = playing(&pack, &store, till(&StandIn::default()));
    pair.click(&format!("{}.List.Cost", screen(&pair)));
    pair.fed_frames(20);
    assert_eq!(
        label(&pair, "Info"),
        "100 coins: PriceInRobux 300. A pouch of 100 coins.\nGold: PriceInRobux 499. It shines."
    );
    let [_, price, message] = prompt(&mut pair, "BuyRetired");
    assert_eq!(price, "");
    assert!(message.contains("not for sale"), "{message}");
}

#[test]
fn a_place_played_from_its_file_charges_nobody() {
    let (pack, store) = (pack(), Shared::new());
    let mut pair = playing(&pack, &store, Box::<Practice>::default());
    let [_, price, message] = prompt(&mut pair, "BuyCoins");
    assert_eq!(price, "$3.00");
    assert!(message.contains("You will not be charged"), "{message}");
    press(&mut pair, "Buy");
    pair.fed_frames(A_WHILE);
    assert!(pair.client.take_shop_page().is_none());
    assert_eq!(label(&pair, "Coins"), "Coins: 100");
    assert_eq!((store.sales(), store.stages()), (Vec::new(), Vec::new()));
}

/// The relay of the game played alone, which sells what the place does.
fn relay() -> relays::StandIn {
    relays::StandIn::new(&[
        ("product/3754210372", "3.00"),
        ("product/3754210613", "1.50"),
        ("pass/2134460523", "12.50"),
    ])
}

/// The game's way to its relay, as the game played alone opens it.
fn through(relay: &relays::StandIn) -> Box<dyn Checkout> {
    Box::new(relay.relay().open(Box::new(relay.clone())).unwrap())
}

#[test]
fn alone_a_product_is_given_once_by_the_relays_receipt() {
    let (pack, store, relay) = (pack(), Shared::new(), relay());
    // Its payments are made on a page, which an app on Android may not sell by.
    let offer = |platform| through(&relay).offer(platform, Goods::Product, 3754210372);
    assert!(offer(Platform::Desktop).is_some_and(|offer| offer.product.is_none()));
    assert_eq!(offer(Platform::Android), None);
    let mut pair = playing(&pack, &store, through(&relay));
    assert_eq!(prompt(&mut pair, "BuyCoins")[1], "$3.00");
    let order = go_to_pay(&mut pair);
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Coins"), "Coins: 0", "nobody has paid");
    relay.approve(&order);
    until(&mut pair, "the coins are given", has_coins(100));
    press(&mut pair, "Close");
    drop(pair);

    // The next time the game is played it has nothing to ask, and gives nothing more.
    let asked = relay.asked();
    let mut pair = playing(&pack, &store, through(&relay));
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Coins"), "Coins: 100");
    assert_eq!((relay.asked(), relay.taken()), (asked, 1));

    // The receipt of what was given is of no use for another order of the same thing.
    prompt(&mut pair, "BuyCoins");
    let second = go_to_pay(&mut pair);
    relay.answer_receipts(Some(relay.receipt(&order)));
    relay.approve(&second);
    pair.fed_frames(3 * A_WHILE);
    assert_eq!(label(&pair, "Coins"), "Coins: 100");
    relay.answer_receipts(None);
    until(&mut pair, "its own is", has_coins(200));
    assert_eq!(relay.taken(), 2);
}

#[test]
fn alone_a_receipt_nobody_but_the_relay_signed_gives_nothing() {
    let (pack, store, relay) = (pack(), Shared::new(), relay());
    let mut pair = playing(&pack, &store, through(&relay));
    prompt(&mut pair, "BuyVip");
    let order = go_to_pay(&mut pair);
    let other = [9; 32];
    let own = [7; 32];
    let altered = {
        // What it says is changed after it was signed.
        let theirs = relay.forge(&order, own, |said| said["item"] = "pass/1".into());
        let (_, signature) = theirs.split_once('.').unwrap();
        let ours = relay.receipt(&order);
        format!("{}.{signature}", ours.split_once('.').unwrap().0)
    };
    relay.approve(&order);
    let owned = "Gold: not owned, Vip: owned";
    for bad in [
        relay.forge(&order, other, |_| {}),
        altered,
        relay.forge(&order, own, |said| said["item"] = "pass/2134157908".into()),
        relay.forge(&order, own, |said| said["game"] = "5".into()),
        relay.forge(&order, own, |said| said["player"] = "7".into()),
        "nonsense".to_owned(),
    ] {
        relay.answer_receipts(Some(bad));
        let asked = relay.asked();
        until(&mut pair, "it is looked at", |_| relay.asked() > asked + 1);
        assert_ne!(label(&pair, "Passes"), owned);
    }
    // The player's money was taken, so the true one is still taken when it comes.
    relay.answer_receipts(None);
    until(&mut pair, "it is owned", |pair| {
        label(pair, "Passes") == owned
    });
}

#[test]
fn alone_a_payment_made_as_the_game_closed_is_given_the_next_time() {
    let (pack, store, relay) = (pack(), Shared::new(), relay());
    let mut pair = playing(&pack, &store, through(&relay));
    prompt(&mut pair, "BuyCoins");
    let order = go_to_pay(&mut pair);
    drop(pair);
    relay.approve(&order);

    // First with no network.
    relay.break_down(true);
    let mut pair = playing(&pack, &store, through(&relay));
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Coins"), "Coins: 0");
    drop(pair);
    relay.break_down(false);
    let mut pair = playing(&pack, &store, through(&relay));
    until(&mut pair, "the coins are given", has_coins(100));
    assert_eq!(relay.taken(), 1);
}

#[test]
fn alone_what_does_not_go_through_gives_nothing() {
    let (pack, store, relay) = (pack(), Shared::new(), relay());
    let mut pair = playing(&pack, &store, through(&relay));
    prompt(&mut pair, "BuyCoins");
    let order = go_to_pay(&mut pair);
    relay.decline(&order);
    until(&mut pair, "the player is told", |pair| {
        message(pair).contains("did not go through")
    });
    press(&mut pair, "Close");

    // Nobody answers, or the price is not the one that was shown.
    relay.break_down(true);
    prompt(&mut pair, "BuyCoins");
    press(&mut pair, "Buy");
    until(&mut pair, "it is said", |pair| {
        message(pair).contains("You have not been charged")
    });
    assert!(pair.client.take_shop_page().is_none());
    press(&mut pair, "Close");
    relay.break_down(false);
    relay.reprice("product/3754210372", "4.00");
    prompt(&mut pair, "BuyCoins");
    press(&mut pair, "Buy");
    until(&mut pair, "it is said", |pair| {
        message(pair).contains("You have not been charged")
    });
    assert!(pair.client.take_shop_page().is_none());
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Coins"), "Coins: 0");
    assert_eq!(relay.taken(), 0);
}

#[test]
fn alone_a_payment_nobody_agrees_to_ends_the_prompt() {
    let (pack, store, relay) = (pack(), Shared::new(), relay());
    let mut pair = playing(&pack, &store, through(&relay));
    prompt(&mut pair, "BuyCoins");
    go_to_pay(&mut pair);
    let before = relay.asked();
    let mut minutes = 0;
    while !message(&pair).contains("You have not paid yet") {
        assert!(minutes < 25, "the prompt never ends");
        for _ in 0..12 {
            pair.server.pump_steps(300);
            pair.fed_frames(2);
        }
        minutes += 1;
    }
    let asked = relay.asked() - before;
    assert!((5..=150).contains(&asked), "asked {asked} times");
    assert_eq!(relay.taken(), 0);
}

#[test]
fn the_relay_is_the_one_the_games_pack_names() {
    let builder = placewright_assets::content::engine_with(Effort::Quick).unwrap();
    let mut index = builder.build("test", Sides::BOTH).unwrap().index;
    let known = placewright_payments::providers();
    let relay_of = |index: &_| crate::session::roles::sells_of(index, known).relay;
    assert_eq!(relay_of(&index), None);
    let there = relay().relay();
    index.relay = Some(placewright_pack::RelayAt {
        address: there.address().to_owned(),
        key: there.key().to_owned(),
    });
    let index = placewright_pack::Index::parse(index.write().as_bytes()).unwrap();
    assert_eq!(relay_of(&index), Some(there));
    let mut odd = index.clone();
    odd.relay.as_mut().unwrap().address = "http://elsewhere".to_owned();
    assert_eq!(relay_of(&odd), None);
}
