use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::LazyLock;
use std::time::Duration;

use base64::prelude::{Engine, BASE64_URL_SAFE_NO_PAD};
use placewright_roles::{
    DeviceStore, GameId, Looked, Money, Order, Stands, StoreSaid, StoreSale, Subscription,
    SubscriptionId, Tend, Tended,
};
use placewright_testkit::keys::RsaKey;
use serde_json::{json, Value};

use super::catalog::{send, Prices, Sent};
use super::stand_in::{key_file, key_file_of, settings, Google, ADMIN, EMAIL};
use super::*;
use crate::fake_store::Goes;
use crate::hosts::Job;
use crate::{Item, Sales};

const APP: &str = "com.studio.game";
const OTHER_APP: &str = "com.studio.game.alone";

/// The service account's key, and the app's.
static ACCOUNT: LazyLock<RsaKey> = LazyLock::new(RsaKey::make);
static LICENCE: LazyLock<RsaKey> = LazyLock::new(RsaKey::make);

fn google() -> Google {
    let sign = |text: &[u8]| LICENCE.sign_sha1(text);
    Google::new(&[APP, OTHER_APP], &ACCOUNT.public(), sign)
}

fn hosted(app: &str) -> Settings {
    settings(app, &key_file(&ACCOUNT.pem()), "")
}

fn alone(app: &str) -> Settings {
    settings(app, "", &LICENCE.public())
}

fn id(unique: &str) -> OrderId {
    OrderId {
        game: GameId(7),
        user: 12,
        unique: unique.to_owned(),
    }
}

fn bill(id: &OrderId) -> Bill {
    Bill {
        through: "google-play".to_owned(),
        order: id.clone(),
        goods: Goods::Product,
        item: 71,
        name: "Coins".to_owned(),
        amount: Money::new(300, "USD").unwrap(),
        back: None,
    }
}

fn order(begun: &str, token: &str) -> Order {
    Order {
        goods: Goods::Product,
        item: 71,
        robux: 300,
        through: "google-play".to_owned(),
        amount: None,
        place: 1,
        made_ms: 1_000,
        begun: Some(begun.to_owned()),
        token: Some(token.to_owned()),
        paid: None,
    }
}

/// An order that has begun, and the purchase of it as a device makes it.
fn sale(teller: &mut dyn Teller, id: &OrderId) -> StoreSale {
    let Ok(Begun::Store { product, account }) = teller.begin(&bill(id)) else {
        panic!("it is sold by the store");
    };
    assert_eq!(product, "product_71");
    StoreSale {
        product,
        account,
        order: id.unique.clone(),
        monthly: false,
    }
}

/// A hosted game at work, one purchase made for its order, and that order.
struct Scene {
    google: Google,
    teller: Box<dyn Teller>,
    id: OrderId,
    token: String,
    order: Order,
}

fn scene() -> Scene {
    let google = google();
    let mut teller = GooglePlay.open(&hosted(APP), Box::new(google.clone()));
    let id = id("a1");
    let sale = sale(&mut *teller, &id);
    let token = google.sell(1, &sale);
    let order = order("product_71", &google.handed(&token));
    Scene {
        google,
        teller,
        id,
        token,
        order,
    }
}

impl Scene {
    fn look(&mut self) -> Looked {
        self.teller.look(&self.id, &self.order)
    }
}

fn paid(receipt: &str, is_test: bool) -> Looked {
    Looked::Paid {
        amount: None,
        receipt: receipt.to_owned(),
        is_test,
    }
}

fn not_its(looked: &Looked) -> &str {
    match looked {
        Looked::NotIts(why) => why,
        other => panic!("{other:?}"),
    }
}

fn unknown(looked: &Looked) -> &str {
    match looked {
        Looked::Unknown(why) => why,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_purchase_is_consumed_once_and_is_paid_ever_after() {
    let mut scene = scene();
    for _ in 0..3 {
        assert_eq!(scene.look(), paid("GPA.1", false));
    }
    assert_eq!(scene.google.consumed(), 1);
    assert_eq!(scene.google.tokens_given(), 1, "the access token is kept");

    // A token Google takes no more is asked for anew.
    scene.google.forget_tokens();
    assert_eq!(scene.look(), paid("GPA.1", false));
    assert_eq!(scene.google.tokens_given(), 2);
}

#[test]
fn what_a_player_is_known_by_tells_nothing_of_them() {
    let scene = scene();
    let account = account_of(&scene.id);
    assert!(account.len() == 32 && account.bytes().all(|b| b.is_ascii_hexdigit()));
    let other = OrderId {
        user: 13,
        ..scene.id.clone()
    };
    assert_ne!(account, account_of(&other));
}

#[test]
fn a_crash_between_any_two_steps_gives_once() {
    // After Google consumed it, and before the server heard so.
    let mut scene = scene();
    scene.google.lose_next_consume();
    assert!(unknown(&scene.look()).contains("closed"));
    assert_eq!(scene.google.consumed(), 1);
    assert_eq!(scene.look(), paid("GPA.1", false));

    // After the server heard so, and before it wrote that it is paid: another server asks.
    let again = Box::new(scene.google.clone());
    scene.teller = GooglePlay.open(&hosted(APP), again);
    assert_eq!(scene.look(), paid("GPA.1", false));
    assert_eq!(scene.google.consumed(), 1);
}

#[test]
fn a_purchase_google_does_not_consume_is_not_paid_yet() {
    let mut scene = scene();
    scene.google.fail_next_consume();
    assert!(unknown(&scene.look()).contains("500"));
    assert_eq!(scene.google.consumed(), 0);
    assert_eq!(scene.look(), paid("GPA.1", false));
}

#[test]
fn a_purchase_of_anything_else_is_not_the_orders() {
    type Change = fn(&mut stand_in::Purchase);
    let others: [(Change, &str); 6] = [
        (|one| one.order = "b2".to_owned(), "another order"),
        (|one| one.account = "someone".to_owned(), "another player"),
        (|one| one.account.clear(), "another player"),
        (
            |one| one.product = "product_72".to_owned(),
            "another product",
        ),
        (
            |one| one.app = OTHER_APP.to_owned(),
            "knows no such purchase",
        ),
        (
            |one| {
                one.order.clear();
                one.account.clear();
            },
            "names no order",
        ),
    ];
    for (change, why) in others {
        let mut scene = scene();
        scene.google.change(&scene.token, change);
        let looked = scene.look();
        assert!(not_its(&looked).contains(why), "{looked:?}");
        assert_eq!(scene.google.consumed(), 0, "{why}");
    }
}

#[test]
fn a_token_that_is_none_is_asked_of_nobody() {
    let mut scene = scene();
    let asked = scene.google.asked();
    for token in ["", "..", "../../x", "a/b", "a?b", "a:consume", "a b,x,y"] {
        scene.order.token = Some(token.to_owned());
        assert!(not_its(&scene.look()).contains("no token"), "{token}");
    }
    assert_eq!(scene.google.asked(), asked);
    scene.order.token = Some("made-up".to_owned());
    assert!(not_its(&scene.look()).contains("knows no such"));
}

#[test]
fn each_state_of_a_purchase_is_told_apart() {
    let mut scene = scene();
    let token = scene.token.clone();
    scene.google.change(&token, |one| one.state = "PENDING");
    assert_eq!(scene.look(), Looked::Coming);
    assert_eq!(scene.google.consumed(), 0);
    scene.google.change(&token, |one| one.state = "CANCELLED");
    assert!(matches!(scene.look(), Looked::Over(why) if why.contains("cancelled")));
    scene.google.change(&token, |one| one.state = "NEW_TO_US");
    assert!(unknown(&scene.look()).contains("NEW_TO_US"));
    scene.google.change(&token, |one| {
        one.state = "PURCHASED";
        one.quantity = 2;
    });
    assert!(matches!(scene.look(), Looked::Over(why) if why.contains("2 were bought")));
    assert_eq!(scene.google.consumed(), 0);
    // One of a tester, for nothing.
    scene.google.change(&token, |one| {
        one.quantity = 1;
        one.is_test = true;
        one.number = None;
    });
    assert_eq!(scene.look(), paid("Google Play", true));
}

#[test]
fn a_game_that_is_two_apps_finds_the_purchase_of_either() {
    let mut scene = scene();
    let asks = Box::new(scene.google.clone());
    scene.teller = GooglePlay.open(&hosted(&format!("{APP}, {OTHER_APP}")), asks);
    let token = scene.token.clone();
    let move_it = |one: &mut stand_in::Purchase| one.app = OTHER_APP.to_owned();
    scene.google.change(&token, move_it);
    assert_eq!(scene.look(), paid("GPA.1", false));
}

/// What Google may answer with, and a part of what the developer is told of each.
const FAULTS: [(u16, &str, &str, &str); 8] = [
    (
        401,
        "permissionDenied",
        "The current user has insufficient permissions",
        "see that the address is invited",
    ),
    (
        403,
        "PERMISSION_DENIED",
        "The caller does not have permission",
        "see that the address is invited",
    ),
    (
        403,
        "accessNotConfigured",
        "Not enabled",
        "Choose Enable on its page",
    ),
    (403, "dailyLimitExceeded", "Too many", "too often"),
    (429, "RESOURCE_EXHAUSTED", "Too many", "too often"),
    (500, "backendError", "Internal error", "Try again later"),
    (503, "UNAVAILABLE", "Busy", "Try again later"),
    (
        404,
        "applicationNotFound",
        "No application was found",
        "has no app",
    ),
];

#[test]
fn a_fault_of_googles_leaves_the_order_as_it_was() {
    let mut scene = scene();
    for (status, reason, message, told) in FAULTS {
        scene.google.answers(Some((status, reason, message)));
        let looked = scene.look();
        assert!(unknown(&looked).contains(told), "{reason}: {looked:?}");
    }
    scene.google.answers(None);
    scene.google.break_down(true);
    assert!(unknown(&scene.look()).contains("closed"));
    scene.google.break_down(false);
    assert_eq!(scene.google.consumed(), 0);
    assert_eq!(scene.look(), paid("GPA.1", false));
}

#[test]
fn the_check_says_what_is_wrong_in_plain_words() {
    let google = google();
    let works = GooglePlay.check(&hosted(APP), &google).unwrap();
    assert!(works.contains(APP), "{works}");
    for (status, reason, message, told) in FAULTS {
        google.answers(Some((status, reason, message)));
        let fault = GooglePlay.check(&hosted(APP), &google).unwrap_err();
        assert!(fault.why.contains(told), "{reason}: {fault:?}");
    }
    google.answers(None);
    let fault = GooglePlay.check(&hosted("com.studio.none"), &google);
    let fault = fault.unwrap_err();
    assert!(fault.why.contains("has no app") && fault.warns, "{fault:?}");

    // Google goes by the permissions for purchases in hours.
    google.allows(EMAIL, false, false);
    let fault = GooglePlay.check(&hosted(APP), &google).unwrap_err();
    assert!(
        fault.warns && fault.why.contains("up to a day"),
        "{fault:?}"
    );
    // A server is not to have a key that changes the app.
    google.allows(EMAIL, true, true);
    let fault = GooglePlay.check(&hosted(APP), &google).unwrap_err();
    assert!(
        fault.warns && fault.why.contains("publish updates"),
        "{fault:?}"
    );
    google.allows(EMAIL, true, false);

    // The developer's own may send products, or is told how to let it.
    let store = GooglePlay.store().unwrap();
    let check = |email: &str| {
        let key = key_file_of(email, &ACCOUNT.pem());
        (store.check)(&key, &settings(APP, "", ""), &google)
    };
    assert!(check(ADMIN).unwrap().contains(APP));
    let fault = check(EMAIL).unwrap_err();
    assert!(!fault.warns && fault.why.contains("then Save"), "{fault:?}");
    assert!(google.writes().is_empty());

    google.break_down(true);
    assert!(GooglePlay.check(&hosted(APP), &google).is_err());
    google.break_down(false);
    google.refuses_key("invalid_client");
    let fault = GooglePlay.check(&hosted(APP), &google).unwrap_err();
    assert!(fault.why.contains("invalid_client"), "{fault:?}");

    // The key of another account, which Google's public half does not fit.
    let google = Google::new(&[APP], &LICENCE.public(), |_| String::new());
    let fault = GooglePlay.check(&hosted(APP), &google).unwrap_err();
    assert!(fault.why.contains("invalid_grant"), "{fault:?}");

    let said = GooglePlay.check(&alone(APP), &google).unwrap();
    assert!(said.contains("cannot be asked"), "{said}");
}

#[test]
fn a_key_that_will_not_do_is_refused_and_not_repeated() {
    let whole = key_file(&ACCOUNT.pem());
    assert!(service::Account::read(&whole).is_ok());
    let mut other: Value = serde_json::from_str(&whole).unwrap();
    let secret = "S3CRET";
    let mut wrong = vec![secret.to_owned(), whole[..whole.len() - 9].to_owned()];
    for (name, value) in [
        ("type", json!("authorized_user")),
        ("client_email", json!("S3CRET")),
        ("private_key", json!("S3CRET")),
        ("private_key", Value::Null),
    ] {
        let was = std::mem::replace(&mut other[name], value);
        wrong.push(other.to_string());
        other[name] = was;
    }
    for text in wrong {
        let why = service::Account::read(&text).err().unwrap();
        assert!(!why.contains(secret), "{why}");
    }
    // A server with a key that is damaged sends no player to pay.
    let mut settings = hosted(APP);
    settings.insert(SERVICE_ACCOUNT.to_owned(), "{}".to_owned());
    let mut teller = GooglePlay.open(&settings, Box::new(google()));
    assert!(teller.begin(&bill(&id("a1"))).is_err());
}

/// What is remembered of a key file is as good as the file, and fits where it is kept.
#[test]
fn a_key_file_is_kept_short_and_in_one_run() {
    let mut file: Value = serde_json::from_str(&key_file(&ACCOUNT.pem())).unwrap();
    file["client_x509_cert_url"] = json!("https://example.com/a cert".repeat(40));
    let whole = serde_json::to_string_pretty(&file).unwrap();
    let from_file = GooglePlay.key_file(SERVICE_ACCOUNT).unwrap();
    let short = (from_file.read)(&whole).unwrap();
    assert!(!short.contains(char::is_whitespace) && short.len() < 2_300);
    let google = google();
    for text in [&whole, &short] {
        let said = GooglePlay.check(&settings(APP, text, ""), &google);
        assert!(said.is_ok(), "{said:?}");
    }
    let why = (from_file.read)(&whole.replace("BEGIN", "BEGAN")).unwrap_err();
    assert!(!why.contains("BEGAN"), "{why}");
    assert!(GooglePlay.key_file(LICENCE_KEY).is_none());
}

#[test]
fn the_ids_of_apps_and_products_are_as_google_has_them() {
    for good in [APP, "a.b", "com.Studio.my_game2", "a.b , c.d"] {
        assert!(check_apps(good).is_ok(), "{good}");
    }
    for bad in ["", "game", "com.", "com.2d", "com.a-b", "a.b,", "a.b/c"] {
        assert!(check_apps(bad).is_err(), "{bad}");
    }
    let pass = GooglePlay.product(Goods::Pass, 9);
    assert_eq!(pass.as_deref(), Some("pass_9"));
}

/// A game played alone at work, and one purchase made for its order.
fn scene_alone() -> Scene {
    let google = google();
    let mut teller = GooglePlay.open_alone(&alone(APP)).unwrap().unwrap();
    let id = id("a1");
    let sale = sale(&mut *teller, &id);
    let token = google.sell(1, &sale);
    let order = order("product_71", &google.handed(&token));
    Scene {
        google,
        teller,
        id,
        token,
        order,
    }
}

#[test]
fn a_game_played_alone_believes_what_google_signed() {
    let mut scene = scene_alone();
    let receipt = "GPA.1".to_owned();
    assert_eq!(scene.look(), Looked::ToFinish { receipt });
    assert_eq!(scene.google.asked(), 0, "nobody is asked");
    // For nothing, as with what has no number.
    scene.google.change(&scene.token, |one| one.number = None);
    scene.order.token = Some(scene.google.handed(&scene.token));
    let receipt = "Google Play".to_owned();
    assert_eq!(scene.look(), Looked::ToFinish { receipt });
}

#[test]
fn a_game_played_alone_believes_nothing_else() {
    let mut scene = scene_alone();
    let good = scene.order.token.clone().unwrap();
    let parts: Vec<_> = good.split(',').map(str::to_owned).collect();
    let [token, json, signature] = <[String; 3]>::try_from(parts).unwrap();
    let text = BASE64_URL_SAFE_NO_PAD.decode(&json).unwrap();
    let text = String::from_utf8(text).unwrap();

    // Signed by someone else; altered after Google signed it; with the signature of another
    // purchase; and with none.
    let other = scene.google.sell(
        1,
        &StoreSale {
            product: "product_71".to_owned(),
            account: account_of(&scene.id),
            order: "b2".to_owned(),
            monthly: false,
        },
    );
    let other = scene.google.handed(&other);
    let others = other.rsplit(',').next().unwrap();
    let altered = text.replace("GPA.1", "GPA.9");
    assert_ne!(altered, text);
    for forged in [
        handed(&token, &text, &ACCOUNT.sign_sha1(text.as_bytes())),
        handed(&token, &altered, &signature),
        handed(&token, &text, others),
        handed(&token, &text, ""),
        handed(&token, &text, "not base64"),
    ] {
        scene.order.token = Some(forged);
        assert!(not_its(&scene.look()).contains("not signed"));
    }
    // The signature is good, and the token is not the one that is signed.
    scene.order.token = Some(handed("another", &text, &signature));
    assert!(not_its(&scene.look()).contains("token is of another"));
    for broken in [token.as_str(), "", "a,b", "a,b,c", ",,"] {
        scene.order.token = Some(broken.to_owned());
        not_its(&scene.look());
    }
    // A true purchase, of another order.
    scene.order.token = Some(other);
    assert!(not_its(&scene.look()).contains("another order"));
    scene.order.token = Some(good);
    assert!(matches!(scene.look(), Looked::ToFinish { .. }));
}

#[test]
fn a_game_played_alone_is_told_of_every_other_purchase_apart() {
    type Change = fn(&mut stand_in::Purchase);
    let others: [(Change, &str); 5] = [
        (|one| one.order = "b2".to_owned(), "another order"),
        (|one| one.account = "someone".to_owned(), "another player"),
        (
            |one| one.product = "product_72".to_owned(),
            "another product",
        ),
        (|one| one.app = OTHER_APP.to_owned(), "another app"),
        (
            |one| {
                one.order.clear();
                one.account.clear();
            },
            "names no order",
        ),
    ];
    for (change, why) in others {
        let mut scene = scene_alone();
        scene.google.change(&scene.token, change);
        scene.order.token = Some(scene.google.handed(&scene.token));
        let looked = scene.look();
        assert!(not_its(&looked).contains(why), "{looked:?}");
    }
    let mut scene = scene_alone();
    let mut look = |change: Change| {
        scene.google.change(&scene.token, change);
        scene.order.token = Some(scene.google.handed(&scene.token));
        scene.order.clone()
    };
    let pending = look(|one| one.state = "PENDING");
    let cancelled = look(|one| one.state = "CANCELLED");
    let two = look(|one| {
        one.state = "PURCHASED";
        one.quantity = 2;
    });
    let teller = alone::Alone::new(&alone(APP)).unwrap();
    let day = 24 * 60 * 60 * 1000;
    let at = |order, now| teller.stands(&scene.id, order, now);
    assert_eq!(at(&pending, day), Err(Looked::Coming));
    assert!(matches!(at(&pending, 31 * day), Err(Looked::Over(_))));
    assert!(matches!(at(&cancelled, day), Err(Looked::Over(_))));
    assert!(matches!(at(&two, day), Err(Looked::Over(_))));
}

#[test]
fn a_licence_key_is_the_whole_of_an_rsa_key() {
    let key = LICENCE.public();
    let both = format!("{key}, {}", ACCOUNT.public());
    for good in [
        key.as_str(),
        &format!("{}\n{}", &key[..64], &key[64..]),
        &both,
    ] {
        assert!(alone::Licences::read(good).is_ok(), "{good}");
    }
    let account = key_file(&ACCOUNT.pem());
    for bad in ["", "MIIB", &key[..key.len() - 8], &key[4..], &account] {
        assert!(alone::Licences::read(bad).is_err(), "{bad}");
    }
}

#[test]
fn the_store_of_a_device_keeps_a_purchase_until_it_is_finished() {
    let google = google();
    google.prices(&[("product_71", "3,49 €")]);
    google.goes(Goes::Bought);
    let mut teller = GooglePlay.open_alone(&alone(APP)).unwrap().unwrap();
    let id = id("a1");
    let sale = sale(&mut *teller, &id);
    let mut device = google.on_device(1);
    device.price("product_71", false);
    device.buy(&sale);
    let said = device.poll();
    let [StoreSaid::Price { price, .. }, StoreSaid::Purchase { token, .. }] = &said[..] else {
        panic!("{said:?}");
    };
    assert_eq!(price.as_deref(), Some("3,49 €"));
    device.buy(&sale);
    assert!(matches!(&device.poll()[..], [StoreSaid::Failed { .. }]));
    // It is finished and nobody is told; asked again, it is said.
    google.lose_next_consume();
    device.finish("a1", token);
    assert_eq!(device.poll(), []);
    device.finish("a1", token);
    let order = "a1".to_owned();
    assert_eq!(device.poll(), [StoreSaid::Finished { order }]);
    assert_eq!(google.consumed(), 1);
    device.unfinished();
    assert_eq!(device.poll(), []);
}

fn item(id: u64, name: &str, robux: Option<u64>) -> Item {
    Item {
        id,
        name: name.to_owned(),
        description: String::new(),
        robux,
        money: None,
        icon: None,
        fetched: false,
    }
}

fn sales() -> Sales {
    Sales {
        products: vec![
            item(71, "Coins", Some(300)),
            item(72, "A hat", Some(299)),
            item(73, "Not for sale", None),
        ],
        passes: vec![item(9, "VIP", Some(300))],
        ..Sales::default()
    }
}

struct Sending {
    google: Google,
    stop: AtomicBool,
    said: RefCell<Vec<(String, f32)>>,
    /// Stops it once this much was said.
    stop_at: usize,
}

impl Sending {
    fn new() -> Sending {
        Sending {
            google: google(),
            stop: AtomicBool::new(false),
            said: RefCell::default(),
            stop_at: usize::MAX,
        }
    }

    fn send(&self, app: &str, sales: &Sales, prices: Prices) -> Result<Sent, Fault> {
        self.said.take();
        let say = |what: &str, done: f32| {
            self.said.borrow_mut().push((what.to_owned(), done));
            if self.said.borrow().len() == self.stop_at {
                self.stop.store(true, Ordering::Relaxed);
            }
        };
        let job = Job {
            asks: &self.google,
            stop: &self.stop,
            say: &say,
            wait: Duration::ZERO,
        };
        // The server's key is not asked for, and would not do.
        let (key, settings) = (key_file_of(ADMIN, &ACCOUNT.pem()), settings(app, "", ""));
        send(&key, &settings, sales, catalog::LANGUAGE, prices, &job)
    }
}

fn price(product: &Value, region: &str) -> Value {
    let option = &product["purchaseOptions"][0];
    let regions = option["regionalPricingAndAvailabilityConfigs"].as_array();
    let mut regions = regions.unwrap().iter();
    let one = regions.find(|one| one["regionCode"] == region).unwrap();
    one["price"].clone()
}

#[test]
fn the_list_is_put_in_google_play_and_kept_to_the_projects() {
    let sending = Sending::new();
    let mut sales = sales();
    let sent = sending.send(APP, &sales, Prices::Keep).unwrap();
    assert_eq!(sent.made, ["product_71", "product_72", "pass_9"]);
    assert!(sent.changed.is_empty() && sent.same.is_empty() && sent.refused.is_empty());
    let coins = sending.google.product(APP, "product_71").unwrap();
    let listing = json!({ "languageCode": "en-US", "title": "Coins", "description": "Coins" });
    assert_eq!(coins["listings"], json!([listing]));
    assert_eq!(coins["purchaseOptions"][0]["state"], "ACTIVE");
    let dollars =
        |units: &str, nanos: u32| json!({ "currencyCode": "USD", "units": units, "nanos": nanos });
    assert_eq!(price(&coins, "US"), dollars("3", 0));
    assert_eq!(price(&coins, "JP")["currencyCode"], "JPY");
    let hat = sending.google.product(APP, "product_72").unwrap();
    assert_eq!(price(&hat, "US"), dollars("2", 990_000_000));
    assert!(sending.google.product(APP, "product_73").is_none());
    let said = sending.said.take();
    assert!(said.windows(2).all(|two| two[0].1 < two[1].1), "{said:?}");
    assert!(said[1].0.contains("Coins") && said.last().unwrap().1 < 1.0);

    // Sent again with nothing new, nothing is written.
    sending.google.writes();
    let sent = sending.send(APP, &sales, Prices::Keep).unwrap();
    assert_eq!(sent.same.len(), 3);
    assert_eq!(sending.google.writes(), []);

    // The developer's own price, and words in another language, outlive a new name.
    sending.google.change_product(APP, "product_71", |one| {
        let prices = &mut one["purchaseOptions"][0]["regionalPricingAndAvailabilityConfigs"];
        prices[2]["price"] = dollars("1", 0);
        let german = json!({ "languageCode": "de-DE", "title": "Münzen", "description": "M" });
        one["listings"].as_array_mut().unwrap().push(german);
    });
    sales.products[0].name = "Many coins".to_owned();
    sales.products[0].robux = Some(900);
    let sent = sending.send(APP, &sales, Prices::Keep).unwrap();
    assert_eq!(sent.changed, ["product_71"]);
    let only = ("product_71".to_owned(), "listings".to_owned());
    assert_eq!(sending.google.writes(), [only]);
    let coins = sending.google.product(APP, "product_71").unwrap();
    assert_eq!(coins["listings"][0]["title"], "Many coins");
    assert_eq!(coins["listings"][1]["title"], "Münzen");
    assert_eq!(price(&coins, "US"), dollars("1", 0));

    // Asked to, it sets the price anew, and leaves the product on.
    let sent = sending.send(APP, &sales, Prices::Reset).unwrap();
    assert_eq!(sent.changed.len(), 3);
    let coins = sending.google.product(APP, "product_71").unwrap();
    assert_eq!(price(&coins, "US"), dollars("9", 0));
    assert_eq!(coins["purchaseOptions"][0]["state"], "ACTIVE");
}

#[test]
fn what_the_developer_turned_off_or_made_stays_so() {
    let sending = Sending::new();
    sending.send(APP, &sales(), Prices::Keep).unwrap();
    sending.google.change_product(APP, "product_71", |one| {
        one["purchaseOptions"][0]["state"] = json!("INACTIVE");
    });
    sending.google.change_product(APP, "pass_9", |one| {
        one["purchaseOptions"][0]["purchaseOptionId"] = json!("own");
        one["purchaseOptions"][0]["state"] = json!("DRAFT");
    });
    sending.google.writes();
    let sent = sending.send(APP, &sales(), Prices::Reset).unwrap();
    assert_eq!(sent.off, ["product_71"]);
    assert_eq!(sent.same, ["pass_9"]);
    let off = sending.google.product(APP, "product_71").unwrap();
    assert_eq!(off["purchaseOptions"][0]["state"], "INACTIVE");
    let own = sending.google.product(APP, "pass_9").unwrap();
    assert_eq!(own["purchaseOptions"][0]["state"], "DRAFT");
}

#[test]
fn a_sending_that_was_stopped_goes_on_where_it_was() {
    let mut sending = Sending::new();
    sending.stop_at = 2;
    let fault = sending.send(APP, &sales(), Prices::Keep).unwrap_err();
    assert_eq!(fault.short, "Stopped");
    assert!(sending.google.product(APP, "product_71").is_some());
    assert!(sending.google.product(APP, "product_72").is_none());
    // As if it had been stopped before the first was turned on.
    sending.google.change_product(APP, "product_71", |one| {
        one["purchaseOptions"][0]["state"] = json!("DRAFT");
    });
    sending.stop.store(false, Ordering::Relaxed);
    sending.stop_at = usize::MAX;
    let sent = sending.send(APP, &sales(), Prices::Keep).unwrap();
    assert_eq!(sent.changed, ["product_71"]);
    assert_eq!(sent.made, ["product_72", "pass_9"]);
    let first = sending.google.product(APP, "product_71").unwrap();
    assert_eq!(first["purchaseOptions"][0]["state"], "ACTIVE");
}

#[test]
fn one_product_google_refuses_does_not_keep_the_others_out() {
    let sending = Sending::new();
    sending.google.refuses("product_71");
    let both = format!("{APP},{OTHER_APP}");
    let sent = sending.send(&both, &sales(), Prices::Keep).unwrap();
    assert_eq!(sent.made, ["product_72", "pass_9", "product_72", "pass_9"]);
    let refused: Vec<_> = sent.refused.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(refused, ["product_71", "product_71"]);
    assert!(sent.refused[0].1.why.contains("not valid"));
    assert!(sending.google.product(OTHER_APP, "pass_9").is_some());

    for (status, reason, message, told) in FAULTS {
        sending.google.answers(Some((status, reason, message)));
        let fault = sending.send(APP, &sales(), Prices::Keep).unwrap_err();
        let is_refusal = reason.to_ascii_uppercase().starts_with("PERMISSION");
        let told = if is_refusal { "Admin (all" } else { told };
        assert!(fault.why.contains(told), "{fault:?}");
    }
}

#[test]
fn long_texts_are_cut_to_what_google_takes() {
    let sending = Sending::new();
    let mut sales = sales();
    sales.products[0].name = "ü".repeat(80);
    sales.products[0].description = "ö".repeat(900);
    sales.products[1].name = "  ".to_owned();
    let sent = sending.send(APP, &sales, Prices::Keep).unwrap();
    assert_eq!(sent.made.len(), 3, "{:?}", sent.refused);
    let hat = sending.google.product(APP, "product_72").unwrap();
    assert_eq!(hat["listings"][0]["title"], "72");
}

// ----- Subscriptions -----

fn with_club() -> Sales {
    let mut club = item(5, "The club", Some(499));
    club.description = "A hat.".to_owned();
    Sales {
        subscriptions: vec![club],
        ..Sales::default()
    }
}

const CLUB: &str = "subscription_5";

fn club_price(subscription: &Value, region: &str) -> Value {
    let regions = subscription["basePlans"][0]["regionalConfigs"].as_array();
    let mut regions = regions.unwrap().iter();
    let one = regions.find(|one| one["regionCode"] == region).unwrap();
    one["price"].clone()
}

#[test]
fn a_subscription_is_sent_with_a_monthly_plan_and_kept_to_the_projects() {
    let sending = Sending::new();
    let mut sales = with_club();
    let sent = sending.send(APP, &sales, Prices::Keep).unwrap();
    assert_eq!(sent.made, [CLUB]);
    let club = sending.google.sold_monthly(APP, CLUB).unwrap();
    assert_eq!(club["listings"][0]["title"], "The club");
    let [plan] = &club["basePlans"].as_array().unwrap()[..] else {
        panic!("{club}");
    };
    assert_eq!(
        (&plan["basePlanId"], &plan["state"]),
        (&json!(PLAN), &json!("ACTIVE"))
    );
    let renews = &plan["autoRenewingBasePlanType"];
    assert_eq!(renews["billingPeriodDuration"], "P1M");
    assert_eq!(renews["resubscribeState"], "RESUBSCRIBE_STATE_INACTIVE");
    assert_eq!(club_price(&club, "US")["units"], "4");
    assert_eq!(club_price(&club, "JP")["currencyCode"], "JPY");

    sending.google.writes();
    let sent = sending.send(APP, &sales, Prices::Keep).unwrap();
    assert_eq!(sent.same, [CLUB]);
    assert_eq!(sending.google.writes(), []);

    // A new name alone changes the name alone: benefits written in Play Console stay, and so
    // does the price.
    sending.google.change_sold_monthly(APP, CLUB, |one| {
        one["listings"][0]["benefits"] = json!(["A hat"]);
    });
    sales.subscriptions[0].name = "The best club".to_owned();
    sales.subscriptions[0].robux = Some(900);
    let sent = sending.send(APP, &sales, Prices::Keep).unwrap();
    assert_eq!(sent.changed, [CLUB]);
    let only = (CLUB.to_owned(), "listings".to_owned());
    assert_eq!(sending.google.writes(), [only]);
    let club = sending.google.sold_monthly(APP, CLUB).unwrap();
    assert_eq!(club["listings"][0]["title"], "The best club");
    assert_eq!(club["listings"][0]["benefits"], json!(["A hat"]));
    assert_eq!(club_price(&club, "US")["units"], "4");

    // Asked to, it is given the new price, which the stand-in would refuse to move anyone to.
    sending.google.change_sold_monthly(APP, CLUB, |one| {
        one["basePlans"][0]["regionalConfigs"][0]["newSubscriberAvailability"] = json!(false);
        one["basePlans"][0]["autoRenewingBasePlanType"]["gracePeriodDuration"] = json!("P3D");
        let own = json!({
            "basePlanId": "yearly",
            "regionalConfigs": one["basePlans"][0]["regionalConfigs"],
            "state": "ACTIVE",
        });
        one["basePlans"].as_array_mut().unwrap().push(own);
    });
    let sent = sending.send(APP, &sales, Prices::Reset).unwrap();
    assert_eq!(sent.changed, [CLUB]);
    let club = sending.google.sold_monthly(APP, CLUB).unwrap();
    assert_eq!(club_price(&club, "US")["units"], "9");
    let plan = &club["basePlans"][0];
    assert_eq!(plan["state"], "ACTIVE");
    // What the developer set in Play Console stays.
    assert_eq!(
        plan["regionalConfigs"][0]["newSubscriberAvailability"],
        false
    );
    assert_eq!(
        plan["autoRenewingBasePlanType"]["gracePeriodDuration"],
        "P3D"
    );
    assert_eq!(club["basePlans"][1]["basePlanId"], "yearly");
}

#[test]
fn a_subscriptions_plan_is_turned_on_once_and_left_off_where_it_was_turned_off() {
    let sending = Sending::new();
    sending.send(APP, &with_club(), Prices::Keep).unwrap();
    let set = |state: &str| {
        sending.google.change_sold_monthly(APP, CLUB, |one| {
            one["basePlans"][0]["state"] = json!(state);
        });
    };
    let state = || sending.google.sold_monthly(APP, CLUB).unwrap()["basePlans"][0]["state"].clone();
    // Stopped before it was turned on.
    set("DRAFT");
    let sent = sending.send(APP, &with_club(), Prices::Keep).unwrap();
    assert_eq!(
        (sent.changed, state()),
        (vec![CLUB.to_owned()], json!("ACTIVE"))
    );
    set("INACTIVE");
    let sent = sending.send(APP, &with_club(), Prices::Keep).unwrap();
    assert_eq!(
        (sent.off, state()),
        (vec![CLUB.to_owned()], json!("INACTIVE"))
    );
    // One made in Play Console with no such plan is given it.
    sending.google.change_sold_monthly(APP, CLUB, |one| {
        one["basePlans"] = json!([]);
    });
    let sent = sending.send(APP, &with_club(), Prices::Keep).unwrap();
    assert_eq!(
        (sent.changed, state()),
        (vec![CLUB.to_owned()], json!("ACTIVE"))
    );
    sending.google.refuses(CLUB);
    sending.google.change_sold_monthly(APP, CLUB, |one| {
        one["basePlans"] = json!([]);
    });
    let sent = sending.send(APP, &with_club(), Prices::Keep).unwrap();
    assert_eq!(sent.refused.len(), 1);
}

/// A subscription bought for a record, and that record.
fn monthly(google: &Google, teller: &mut dyn Teller) -> (SubscriptionId, Subscription, String) {
    let id = SubscriptionId {
        game: GameId(7),
        user: 12,
        item: 5,
    };
    let bill = Bill {
        goods: Goods::Subscription,
        item: 5,
        ..bill(&self::id("a1"))
    };
    let Ok(Begun::Store { product, account }) = teller.begin(&bill) else {
        panic!("it is sold by the store");
    };
    assert_eq!(product, CLUB);
    let token = google.sell_monthly(
        1,
        &StoreSale {
            product,
            account,
            order: "EXP-5.a1".to_owned(),
            monthly: true,
        },
    );
    let mut record = Subscription {
        unique: "a1".to_owned(),
        name: "The club".to_owned(),
        through: "google-play".to_owned(),
        robux: 499,
        amount: None,
        place: 1,
        made_ms: 1_000,
        begun: None,
        terms: None,
        token: None,
        standing: placewright_roles::Standing::Pending,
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
    record.hand_in(google.handed_monthly(&token));
    (id, record, token)
}

#[test]
fn a_subscription_on_another_plan_or_of_nobody_is_not_the_records() {
    type Change = fn(&mut super::stand_in::Monthly);
    let changes: [(&str, Change); 4] = [
        ("another base plan", |one| one.plan = "yearly".to_owned()),
        ("outside the game", |one| one.account.clear()),
        ("another player", |one| one.account = "0".repeat(32)),
        ("another subscription", |one| {
            one.product = "subscription_6".to_owned()
        }),
    ];
    for (why, change) in changes {
        let google = google();
        let mut teller = GooglePlay.open(&hosted(APP), Box::new(google.clone()));
        let (id, record, token) = monthly(&google, &mut *teller);
        google.change_monthly(&token, change);
        match teller.tend(&id, &record, Tend::Begin, 2_000) {
            Tended::Gone(said) => assert!(said.contains(why), "{said}"),
            other => panic!("{other:?}"),
        }
        assert!(!google.is_acknowledged(&token));
    }
}

#[test]
fn looking_at_a_subscription_takes_two_calls_and_finds_it_in_either_app() {
    let google = google();
    let both = format!("{OTHER_APP},{APP}");
    let mut teller = GooglePlay.open(&hosted(&both), Box::new(google.clone()));
    let (id, mut record, token) = monthly(&google, &mut *teller);
    google.change_monthly(&token, |one| one.app = APP.to_owned());
    let said = teller.tend(&id, &record, Tend::Begin, 2_000);
    assert!(
        matches!(&said, Tended::Told(told) if told.stands == Stands::Active),
        "{said:?}"
    );
    record.take(&said, 2_000);
    assert!(google.is_acknowledged(&token) && record.is_subscribed(2_001));
    let mut teller = GooglePlay.open(&hosted(APP), Box::new(google.clone()));
    teller.tend(&id, &record, Tend::Look, 3_000);
    let before = google.asked();
    teller.tend(&id, &record, Tend::Look, 4_000);
    assert_eq!(google.asked() - before, 2);
    // Google away, nothing is concluded from it.
    google.break_down(true);
    let said = teller.tend(&id, &record, Tend::Look, 5_000);
    assert!(matches!(said, Tended::Unknown(_)), "{said:?}");
    // An app whose id the server has no more: a paying player's is not given up.
    google.break_down(false);
    let mut teller = GooglePlay.open(&hosted(OTHER_APP), Box::new(google.clone()));
    let said = teller.tend(&id, &record, Tend::Look, 5_000);
    assert!(matches!(said, Tended::Unknown(_)), "{said:?}");
}
