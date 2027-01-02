//! The Purchases step: what the scan finds, what looking up brings and what the developer
//! says instead, and what the payment provider is told for the outputs chosen, with a fake
//! in the service's place. No test reaches the network.

use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use eframe::egui::Theme;
use egui_kittest::kittest::Queryable;
use placewright_download::Failure;
use placewright_packager::project;
use placewright_payments::fake::Fake;
use placewright_payments::{hosts, Fault};
use placewright_roles::Goods;
use placewright_testkit::places;
use placewright_wizard::{LookUp, Notice, Stage, Standalone, Stands, Step, Wizard};

use crate::common;
use crate::screens::{button, harness, labelled, picture, State, TestDialogs};

const FIXTURE: &str = "18-purchases/Purchases.rbxlx";

/// A place that sells two products and a pass, whose ids are kept in tables.
const SHOP: &str = "local Market = game:GetService('MarketplaceService')\n\
    local Products = { Coins = 71, Gems = 72 }\n\
    local pass = { Id = 81 }\n\
    local function buy(id) Market:PromptProductPurchase(player, id) end\n\
    buy(Products.Coins) buy(Products.Gems)\n\
    Market:PromptGamePassPurchase(player, pass.Id)";

fn wizard_on(folder: &std::path::Path, source: &str) -> (Wizard, std::sync::Arc<common::Fake>) {
    let fake = common::Fake::new(&[]);
    let mut wizard = Wizard::new();
    wizard.set_services(fake.services(&folder.join("cache")));
    wizard.start_new();
    let place = common::place_with_script(folder, "Shop.rbxlx", source);
    wizard.add_place(&place).unwrap();
    (wizard, fake)
}

fn give_key(wizard: &mut Wizard) {
    wizard.typed_key().key = "made-up-secret-key-that-is-not-one-1234".to_owned();
    wizard.set_experience(Some(4321));
}

fn wait(wizard: &mut Wizard) {
    let started = Instant::now();
    while wizard.poll_sold() {
        assert!(started.elapsed().as_secs() < 60, "it did not end");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// An item as `name robux`, with a mark on one that was fetched.
fn said(wizard: &Wizard, goods: Goods, id: u64) -> String {
    let items = wizard.project().purchases.items(goods);
    let item = items.iter().find(|item| item.id == id).unwrap();
    let robux = item.robux.map_or("-".to_owned(), |robux| robux.to_string());
    let mark = if item.fetched { "*" } else { "" };
    format!("{} {robux}{mark}", item.name)
}

#[test]
fn what_the_scan_finds_is_listed_and_a_hand_edit_outlasts_every_fetch() {
    let folder = common::folder("purchases-list");
    let (mut wizard, fake) = wizard_on(&folder, SHOP);
    assert!(wizard.sells());
    let all = [
        (Goods::Product, 71),
        (Goods::Product, 72),
        (Goods::Pass, 81),
    ];
    assert_eq!(wizard.sold_to_look_up(false), all);

    // Nothing is asked without the experience's id or a key.
    assert!(wizard.look_up_sold(all.to_vec()).is_err());
    wizard.set_experience(Some(4321));
    assert!(wizard.look_up_sold(all.to_vec()).is_err());
    assert!(fake.take_asked().is_empty());

    give_key(&mut wizard);
    fake.sell(Goods::Product, 71, "100 coins", 300);
    fake.sell(Goods::Pass, 81, "Gold", 499);
    wizard.look_up_sold(all.to_vec()).unwrap();
    wait(&mut wizard);
    assert_eq!(said(&wizard, Goods::Product, 71), "100 coins 300*");
    assert_eq!(said(&wizard, Goods::Pass, 81), "Gold 499*");
    // One that is not known stays, to be filled in by hand, and stops nothing.
    assert_eq!(said(&wizard, Goods::Product, 72), " -");
    let looked = wizard.look_up_of((Goods::Product, 72));
    assert!(matches!(looked, Some(LookUp::Failed(Failure::NotFound))));
    let said_so = |why: &str| why.contains("developer product `72`");
    assert!(matches!(&wizard.notice, Some(Notice::Refused(why)) if said_so(why)));

    let edit = |wizard: &mut Wizard, id, name: &str, robux| {
        let items = wizard.project().purchases.items(Goods::Product);
        let mut item = items.iter().find(|item| item.id == id).unwrap().clone();
        item.name = name.to_owned();
        item.robux = robux;
        wizard.set_sold(Goods::Product, item);
    };
    edit(&mut wizard, 71, "Coins!", Some(250));
    edit(&mut wizard, 72, "Gems", Some(80));
    fake.sell(Goods::Product, 71, "200 coins", 600);
    fake.sell(Goods::Product, 72, "50 gems", 90);
    fake.sell(Goods::Pass, 81, "Golden", 500);
    fake.take_asked();
    let again = wizard.sold_to_look_up(true);
    wizard.look_up_sold(again).unwrap();
    wait(&mut wizard);
    assert_eq!(fake.take_asked(), [81], "what was edited is not asked for");
    assert_eq!(said(&wizard, Goods::Pass, 81), "Golden 500*");

    // Saved, opened and scanned again, with one taken off the list and one added.
    wizard.remove_sold(Goods::Pass, 81);
    *wizard.typed_sold() = (Goods::Product, "73".to_owned());
    wizard.add_sold().unwrap();
    *wizard.typed_sold() = (Goods::Product, "coins".to_owned());
    assert!(wizard.add_sold().is_err());
    let file = folder.join(project::FILE_NAME);
    wizard.save_as(&file).unwrap();
    wizard.open(&file).unwrap();
    assert!(!wizard.changed());
    assert_eq!(said(&wizard, Goods::Product, 71), "Coins! 250");
    assert_eq!(said(&wizard, Goods::Product, 72), "Gems 80");
    assert_eq!(said(&wizard, Goods::Product, 73), " -");
    assert!(wizard.project().purchases.items(Goods::Pass).is_empty());
    wizard.restore_sold();
    assert_eq!(said(&wizard, Goods::Pass, 81), " -");
}

#[test]
fn what_is_edited_while_it_is_fetched_stays_the_developers() {
    let folder = common::folder("purchases-meanwhile");
    let (mut wizard, fake) = wizard_on(&folder, SHOP);
    give_key(&mut wizard);
    fake.sell(Goods::Product, 71, "100 coins", 300);
    fake.hold(true);
    let one = vec![(Goods::Product, 71)];
    wizard.look_up_sold(one).unwrap();
    let mut mine = wizard.project().purchases.items(Goods::Product)[0].clone();
    mine.name = "Mine".to_owned();
    wizard.set_sold(Goods::Product, mine);
    fake.hold(false);
    wait(&mut wizard);
    assert_eq!(said(&wizard, Goods::Product, 71), "Mine -");
}

#[test]
fn a_subscription_is_listed_priced_in_money_and_may_stand_for_premium() {
    let folder = common::folder("purchases-monthly");
    let source = "local Market = game:GetService('MarketplaceService')\n\
        Market:PromptSubscriptionPurchase(player, 'EXP-91')\n\
        Market:PromptPremiumPurchase(player)";
    let (mut wizard, fake) = wizard_on(&folder, source);
    assert!(wizard.sells());
    assert_eq!(wizard.sold_to_look_up(false), [(Goods::Subscription, 91)]);
    *wizard.typed_sold() = (Goods::Subscription, "92".to_owned());
    assert!(wizard.add_sold().is_err(), "it is no id of a subscription");
    *wizard.typed_sold() = (Goods::Subscription, "EXP-92".to_owned());
    wizard.add_sold().unwrap();

    let of = |wizard: &Wizard, id| {
        let items = wizard.project().purchases.items(Goods::Subscription);
        items.iter().find(|item| item.id == id).unwrap().clone()
    };
    let mut item = of(&wizard, 91);
    item.money = Some("4.99".to_owned());
    wizard.set_sold(Goods::Subscription, item);
    wizard.set_premium(Some(92));
    give_key(&mut wizard);
    fake.sell(Goods::Subscription, 92, "Patron", 999);
    wizard
        .look_up_sold(vec![(Goods::Subscription, 92)])
        .unwrap();
    wait(&mut wizard);
    assert_eq!(of(&wizard, 92).robux, Some(999));

    let file = folder.join(project::FILE_NAME);
    wizard.save_as(&file).unwrap();
    wizard.open(&file).unwrap();
    assert!(!wizard.changed());
    assert_eq!(of(&wizard, 91).money.as_deref(), Some("4.99"));
    assert_eq!(wizard.project().purchases.sales.premium, Some(92));
    // What is taken off the list stands for nothing.
    wizard.remove_sold(Goods::Subscription, 92);
    assert_eq!(wizard.project().purchases.sales.premium, None);
    wizard.remove_sold(Goods::Subscription, 91);
    wizard.restore_sold();
    assert_eq!(said(&wizard, Goods::Subscription, 91), " -");

    let mut harness = at_purchases(wizard);
    harness.set_size([1000.0, 1500.0].into());
    harness.run();
    harness.get_by_label("Counts as Roblox Premium").click();
    harness.run();
    assert_eq!(
        harness.state().0.project().purchases.sales.premium,
        Some(91)
    );
}

fn at_purchases(wizard: Wizard) -> egui_kittest::Harness<'static, State> {
    let mut wizard = wizard;
    wizard.go(Step::Purchases);
    assert_eq!(wizard.step(), Step::Purchases);
    let mut harness = harness((wizard, TestDialogs::default()), Theme::Dark);
    harness.run();
    harness
}

/// The project of the fixture place, hosted.
fn fixture() -> Wizard {
    let file = places::path(FIXTURE).with_file_name("placewright.toml");
    let mut wizard = Wizard::new();
    wizard.open(&file).unwrap();
    assert!(!wizard.changed(), "the fixture lists all it sells");
    wizard.set_server(true);
    wizard
}

fn has(harness: &egui_kittest::Harness<'_, State>, words: &str) -> bool {
    harness.query_all_by_label_contains(words).next().is_some()
}

#[test]
fn the_step_is_there_for_a_game_that_sells_alone() {
    let folder = common::folder("purchases-shown");
    let (mut wizard, _) = wizard_on(&folder, "print('nothing is sold')");
    assert!(!wizard.steps().contains(&Step::Purchases));
    assert!(!wizard.can_reach(Step::Purchases));
    wizard.go(Step::Purchases);
    assert_eq!(wizard.step(), Step::Places);
    wizard.go(Step::Game);
    wizard.next();
    assert_eq!(wizard.step(), Step::Build);
    let harness = harness((wizard, TestDialogs::default()), Theme::Dark);
    button(&harness, "6. Build");
    assert!(!has(&harness, "Purchases"));

    let (mut wizard, _) = wizard_on(&common::folder("purchases-sells"), SHOP);
    wizard.go(Step::Game);
    wizard.next();
    assert_eq!(wizard.step(), Step::Purchases);
    wizard.set_sells_alone(false);
    wizard.next();
    assert_eq!(wizard.step(), Step::Build);
    wizard.back();
    let harness = at_purchases(wizard);
    button(&harness, "6. Purchases");
    button(&harness, "7. Build");
}

#[test]
fn the_step_shows_what_is_sold_in_real_money_and_warns_of_guests() {
    let mut wizard = fixture();
    wizard.set_provider_field("paypal", "secret", "a-made-up-secret");
    let mut harness = at_purchases(wizard);
    for (count, what) in [("3", "products"), ("6", "priced"), ("1", "without a price")] {
        harness.get_by_label(count);
        harness.get_by_label(what);
    }
    harness.get_by_label("300 Robux is shown as $3.00");
    // Seen with no scrolling.
    let warning = harness.get_by_label_contains("purchases can be lost");
    assert!(warning.rect().bottom() < 400.0, "{:?}", warning.rect());
    picture(&mut harness, "6-purchases");
    harness.set_size([1000.0, 1500.0].into());
    harness.run();
    picture(&mut harness, "6-purchases-all");
    harness.get_by_label("Developer products: 3");
    harness.get_by_label("Game passes: 2");
    harness.get_by_label("Subscriptions, paid each month: 2");
    harness.get_by_label("$9.99");
    harness.get_by_label("$3.00");
    harness.get_by_label("$12.50");

    let (wizard, _) = harness.state_mut();
    let mut logins = wizard.project().logins.clone();
    logins.guest = false;
    logins.steam = true;
    wizard.set_logins(logins);
    wizard.set_robux_value("EUR", 0.02);
    harness.run();
    assert!(!has(&harness, "purchases can be lost"));
    harness.get_by_label("€6.00");
}

/// Chooses the outputs: the single-player game, the hosted one, or both.
fn choose(wizard: &mut Wizard, alone: bool, hosted: bool) {
    // One is always chosen.
    wizard.set_server(true);
    wizard.set_standalone(match alone {
        true => Standalone::Beside,
        false => Standalone::Off,
    });
    wizard.set_server(hosted);
}

#[test]
fn what_is_asked_goes_by_the_outputs_and_what_was_typed_is_kept() {
    let mut harness = at_purchases(fixture());
    let secret = "a-made-up-secret";
    let relay = "Deploy the relay";
    let guests = "purchases can be lost";

    // The game played alone sells through a relay.
    choose(&mut harness.state_mut().0, true, false);
    harness.run();
    let asked = |harness: &egui_kittest::Harness<'_, State>| {
        let fields = [
            (Role::ComboBox, "PayPal mode"),
            (Role::TextInput, "PayPal client id"),
            (Role::PasswordInput, "PayPal secret"),
        ];
        fields.map(|(role, label)| harness.query_by_role_and_label(role, label).is_some())
    };
    assert_eq!(asked(&harness), [true; 3]);
    assert!(has(&harness, relay) && !has(&harness, guests));
    picture(&mut harness, "6-purchases-single-player");

    // Hosted alone, and both.
    for alone in [false, true] {
        choose(&mut harness.state_mut().0, alone, true);
        harness.run();
        assert_eq!(asked(&harness), [true; 3], "single-player: {alone}");
        assert_eq!(has(&harness, relay), alone);
        assert!(has(&harness, guests));
        let problem = harness.state().0.problem(Step::Purchases).unwrap();
        assert!(problem.starts_with("Give the PayPal secret"), "{problem}");
        assert!(!harness.state().0.can_reach(Step::Build));
    }
    let field = labelled(&harness, Role::PasswordInput, "PayPal secret");
    field.focus();
    field.type_text(secret);
    harness.run();
    let (wizard, _) = harness.state_mut();

    // Nothing typed is lost as the outputs change.
    let before = wizard.project().purchases.clone();
    for (alone, hosted) in [(true, false), (false, true), (true, true)] {
        choose(wizard, alone, hosted);
        assert_eq!(wizard.project().purchases, before);
    }

    // The provider's own word on what will not do.
    wizard.set_provider_field("paypal", "client-id", "two words");
    let problem = wizard.problem(Step::Purchases).unwrap();
    assert!(problem.starts_with("The PayPal client id"), "{problem}");
    choose(wizard, true, false);
    assert_eq!(wizard.problem(Step::Purchases), Some(problem));
    wizard.set_provider_field("paypal", "client-id", "");
    choose(wizard, true, true);
    let problem = wizard.problem(Step::Purchases).unwrap();
    assert!(
        problem.starts_with("Give the PayPal client id"),
        "{problem}"
    );
}

/// A provider that serves both ways of playing is asked about as it declares itself.
#[test]
fn another_providers_fields_are_asked_for_with_no_word_of_the_first() {
    let folder = common::folder("purchases-fake");
    let (mut wizard, _) = wizard_on(&folder, SHOP);
    wizard.offer(&[&Fake]);
    wizard.set_providers(&[&Fake]);
    let mut harness = at_purchases(wizard);
    for (alone, hosted, needs) in [
        (true, false, "Deploy the relay"),
        (false, true, "Give the Fake account"),
        (true, true, "Give the Fake account"),
    ] {
        choose(&mut harness.state_mut().0, alone, hosted);
        harness.run();
        let asked = ["Fake account", "Fake secret"].map(|label| {
            let role = match label {
                "Fake secret" => Role::PasswordInput,
                _ => Role::TextInput,
            };
            harness.query_by_role_and_label(role, label).is_some()
        });
        assert_eq!(asked, [true; 2]);
        assert!(!has(&harness, "PayPal client id"));
        let problem = harness.state().0.problem(Step::Purchases).unwrap();
        assert!(problem.starts_with(needs), "{problem}");
    }
    let (wizard, _) = harness.state_mut();
    wizard.set_provider_field("fake", "account", "us");
    let problem = wizard.problem(Step::Purchases).unwrap();
    assert!(problem.starts_with("Give the Fake secret"), "{problem}");
}

#[test]
fn a_secret_is_remembered_for_its_app_and_is_never_in_the_project_file() {
    let folder = common::folder("purchases-secret");
    let (mut wizard, _) = wizard_on(&folder, SHOP);
    let file = folder.join(project::FILE_NAME);
    let secret = |wizard: &Wizard| {
        let settings = &wizard.paid("paypal").unwrap().settings;
        settings.get("secret").cloned().unwrap_or_default()
    };
    // Typed before the client id it is of.
    wizard.set_provider_field("paypal", "secret", "the-first-secret");
    wizard.save_as(&file).unwrap();
    wizard.set_provider_field("paypal", "client-id", "first");
    assert_eq!(secret(&wizard), "the-first-secret");
    wizard.save().unwrap();
    assert_eq!(secret(&wizard), "the-first-secret");
    assert!(!wizard.changed());
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("client-id = \"first\"") && !text.contains("secret"),
        "{text}"
    );

    // Another app has another, and each comes back with its client id.
    wizard.set_provider_field("paypal", "client-id", "second");
    assert_eq!(secret(&wizard), "");
    wizard.set_provider_field("paypal", "secret", "the-second-secret");
    wizard.save().unwrap();
    wizard.set_provider_field("paypal", "client-id", "first");
    assert_eq!(secret(&wizard), "the-first-secret");
    wizard.start_new();
    assert_eq!(secret(&wizard), "");
    wizard.open(&file).unwrap();
    assert_eq!(secret(&wizard), "the-second-secret");
    assert!(!wizard.changed());

    // One taken away is forgotten.
    wizard.set_provider_field("paypal", "secret", "");
    wizard.save().unwrap();
    wizard.open(&file).unwrap();
    assert_eq!(secret(&wizard), "");
}

#[test]
fn a_slow_fetch_shows_how_far_it_is_and_the_window_goes_on() {
    let folder = common::folder("purchases-slow");
    let (mut wizard, fake) = wizard_on(&folder, SHOP);
    give_key(&mut wizard);
    fake.sell(Goods::Product, 71, "100 coins", 300);
    fake.sell(Goods::Product, 72, "50 gems", 90);
    fake.sell(Goods::Pass, 81, "Gold", 499);
    fake.hold(true);
    wizard.set_server(true);
    let mut harness = at_purchases(wizard);
    harness.set_size([1000.0, 1500.0].into());
    harness.run();
    // Any stage can be opened, whatever comes before it.
    harness
        .get_by_label("2. Names and prices from Roblox")
        .click();
    harness.run();
    button(&harness, "Fetch 3 items").click();
    // The window asks to be drawn again while it goes on, so it is drawn a frame at a time.
    harness.step();
    harness.step();
    harness.get_by_label("Fetching product details: 0 of 3");
    picture(&mut harness, "6-purchases-fetching");

    // Nothing has come, and every frame is drawn at once and hears the developer.
    let field = labelled(&harness, Role::TextInput, "PayPal client id");
    field.focus();
    field.type_text("our-app");
    for _ in 0..10 {
        let began = Instant::now();
        harness.step();
        assert!(began.elapsed() < Duration::from_secs(2), "a frame waited");
    }
    let (wizard, _) = harness.state_mut();
    assert_eq!(wizard.looking_up(), Some((0, 3)));
    let settings = &wizard.paid("paypal").unwrap().settings;
    assert_eq!(settings["client-id"], "our-app");

    fake.hold(false);
    let started = Instant::now();
    while harness.state().0.looking_up().is_some() {
        assert!(started.elapsed().as_secs() < 60, "it did not end");
        std::thread::sleep(Duration::from_millis(5));
        harness.step();
    }
    harness.run();
    harness.get_by_label("Product details fetched.");
    harness.get_by_label("$4.99");
    assert_eq!(fake.take_asked(), [71, 72, 81]);
}

/// Waits until no service is asked any more.
fn wait_setup(wizard: &mut Wizard) {
    let started = Instant::now();
    while wizard.poll_setup() {
        assert!(started.elapsed().as_secs() < 60, "it did not end");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A saved single-player game that sells what [`SHOP`] does, with a price for one of it.
fn alone(name: &str) -> (Wizard, std::sync::Arc<common::Fake>, std::path::PathBuf) {
    let folder = common::folder(name);
    let (mut wizard, fake) = wizard_on(&folder, SHOP);
    choose(&mut wizard, true, false);
    price(&mut wizard, 300);
    let file = folder.join(project::FILE_NAME);
    wizard.save_as(&file).unwrap();
    (wizard, fake, file)
}

fn price(wizard: &mut Wizard, robux: u64) {
    let mut item = wizard.project().purchases.items(Goods::Product)[0].clone();
    item.robux = Some(robux);
    wizard.set_sold(Goods::Product, item);
}

fn give_paypal(wizard: &mut Wizard) {
    wizard.set_provider_field("paypal", "client-id", "our-app");
    wizard.set_provider_field("paypal", "secret", "our-secret");
    wizard.set_provider_field("paypal", "mode", "sandbox");
}

fn said_of(wizard: &Wizard, stage: Stage) -> String {
    match wizard.stands(stage) {
        Stands::Done(said) => said,
        Stands::Wrong(fault) => fault.why,
        other => panic!("{other:?}"),
    }
}

fn fault_of(wizard: &Wizard, stage: Stage) -> Fault {
    match wizard.stands(stage) {
        Stands::Wrong(fault) => fault,
        other => panic!("{other:?}"),
    }
}

#[test]
fn each_service_says_whether_what_was_given_is_right() {
    let (mut wizard, fake, _) = alone("purchases-checks");
    let all = [
        Stage::Provider("paypal"),
        Stage::Catalog,
        Stage::Host,
        Stage::Relay,
    ];
    assert_eq!(wizard.stages(), all);
    choose(&mut wizard, false, true);
    assert_eq!(wizard.stages(), all[..2]);
    choose(&mut wizard, true, false);

    // PayPal: nothing, one that is wrong, one that is right, and that changed.
    assert_eq!(wizard.stands(Stage::Provider("paypal")), Stands::ToDo);
    give_paypal(&mut wizard);
    wizard.set_provider_field("paypal", "secret", "not-it");
    assert_eq!(wizard.stands(Stage::Provider("paypal")), Stands::Given);
    wizard.check_stage(Stage::Provider("paypal")).unwrap();
    assert!(wizard.check_stage(Stage::Host).is_err(), "one at a time");
    wait_setup(&mut wizard);
    let why = said_of(&wizard, Stage::Provider("paypal"));
    assert!(
        why.contains("PayPal does not know") && !why.contains("not-it"),
        "{why}"
    );
    let short = fault_of(&wizard, Stage::Provider("paypal")).short;
    assert_eq!(short, "Client id or secret refused");
    wizard.set_provider_field("paypal", "secret", "our-secret");
    assert_eq!(wizard.stands(Stage::Provider("paypal")), Stands::Given);
    wizard.check_stage(Stage::Provider("paypal")).unwrap();
    wait_setup(&mut wizard);
    assert!(
        matches!(wizard.stands(Stage::Provider("paypal")), Stands::Done(said) if said.contains("sandbox"))
    );

    // The host, which is down first. Its check finds the account.
    let token = hosts::stand_in::token("cloudflare");
    assert_eq!(wizard.stands(Stage::Host), Stands::ToDo);
    wizard.set_host_field("token", token);
    fake.servers.break_down(true);
    wizard.check_stage(Stage::Host).unwrap();
    wait_setup(&mut wizard);
    assert_eq!(
        fault_of(&wizard, Stage::Host).short,
        "Cloudflare answered 503"
    );
    fake.servers.break_down(false);
    wizard.check_stage(Stage::Host).unwrap();
    wait_setup(&mut wizard);
    assert!(
        matches!(wizard.stands(Stage::Host), Stands::Done(said) if said.contains("Made Up Games"))
    );
    assert_eq!(wizard.project().purchases.relay.told["account"], "acc1");

    // Another host has a token of its own, and each is remembered.
    wizard.save().unwrap();
    wizard.set_host(hosts::host("deno").unwrap());
    assert_eq!(wizard.stands(Stage::Host), Stands::ToDo);
    wizard.set_host_field("token", hosts::stand_in::token("deno"));
    wizard.check_stage(Stage::Host).unwrap();
    wait_setup(&mut wizard);
    assert!(matches!(wizard.stands(Stage::Host), Stands::Done(_)));
    wizard.save().unwrap();
    wizard.set_host(hosts::host("cloudflare").unwrap());
    assert_eq!(wizard.project().purchases.relay.told["token"], token);
    wizard.start_new();
    assert_eq!(wizard.project().purchases.relay.told["token"], token);
}

#[test]
fn a_relay_is_deployed_and_deployed_again_when_what_is_sold_changes() {
    let (mut wizard, fake, file) = alone("purchases-deploy");
    let token = hosts::stand_in::token("cloudflare");
    assert!(wizard.cannot_deploy().unwrap().contains("PayPal"));
    give_paypal(&mut wizard);
    assert!(wizard.cannot_deploy().unwrap().contains("Cloudflare"));
    wizard.set_host_field("token", token);
    assert_eq!(wizard.cannot_deploy(), None, "no stage need be walked");
    assert_eq!(wizard.stands(Stage::Relay), Stands::ToDo);

    // PayPal does not know the relay at first: it is said, and the next try goes on.
    fake.servers.know_paypal(false);
    wizard.deploy().unwrap();
    wait_setup(&mut wizard);
    assert!(said_of(&wizard, Stage::Relay).contains("cannot take payments"));
    let name = wizard.project().purchases.relay.name.clone().unwrap();
    fake.servers.know_paypal(true);
    wizard.deploy().unwrap();
    wait_setup(&mut wizard);
    assert!(
        matches!(wizard.stands(Stage::Relay), Stands::Done(_)),
        "{:?}",
        wizard.stands(Stage::Relay)
    );
    assert!(!wizard.changed(), "it is saved with its relay");
    let relay = wizard.project().purchases.relay.at.clone().unwrap();
    assert!(relay.address().contains(&name));
    let there = fake.servers.relay(relay.address()).unwrap();
    assert!(there.files.contains("\"3.00\""));
    assert_eq!(there.secrets["PAYPAL_SECRET"], "our-secret");

    // No secret is in the file, nor the key anywhere here.
    let text = std::fs::read_to_string(&file).unwrap();
    let private = there.secrets["RECEIPT_KEY"]
        .split("\"d\":\"")
        .nth(1)
        .unwrap();
    let private = private.split('"').next().unwrap();
    for secret in [token, "our-secret", private] {
        assert!(!text.contains(secret), "{text}");
    }
    assert!(text.contains(relay.address()) && text.contains(relay.key()));

    // Opened again it is as it was, its token remembered.
    wizard.open(&file).unwrap();
    assert!(matches!(wizard.stands(Stage::Relay), Stands::Done(_)));
    assert_eq!(wizard.stands(Stage::Host), Stands::Given);

    // Dearer, and then with another secret.
    price(&mut wizard, 400);
    assert_eq!(wizard.stands(Stage::Relay), Stands::Behind);
    wizard.deploy().unwrap();
    wait_setup(&mut wizard);
    assert!(matches!(wizard.stands(Stage::Relay), Stands::Done(_)));
    let there = fake.servers.relay(relay.address()).unwrap();
    assert!(there.files.contains("\"4.00\""));
    assert_eq!(
        wizard.project().purchases.relay.at,
        Some(relay.clone()),
        "its key stays"
    );
    wizard.set_provider_field("paypal", "secret", "a-newer-secret");
    assert_eq!(wizard.stands(Stage::Relay), Stands::Behind);
    wizard.deploy().unwrap();
    wait_setup(&mut wizard);
    let there = fake.servers.relay(relay.address()).unwrap();
    assert_eq!(there.secrets["PAYPAL_SECRET"], "a-newer-secret");

    // Taken down at the host, it needs a new key.
    fake.servers.forget_relays();
    price(&mut wizard, 500);
    wizard.deploy().unwrap();
    wait_setup(&mut wizard);
    assert!(said_of(&wizard, Stage::Relay).contains("new key"));
    wizard.renew_relay_key();
    assert_eq!(wizard.stands(Stage::Relay), Stands::ToDo);
    wizard.deploy().unwrap();
    wait_setup(&mut wizard);
    let new = wizard.project().purchases.relay.at.clone().unwrap();
    assert_eq!(new.address(), relay.address());
    assert_ne!(new.key(), relay.key());
}

/// Draws frames until something is so.
fn frames_until(harness: &mut egui_kittest::Harness<'_, State>, so: impl Fn(&Wizard) -> bool) {
    let started = Instant::now();
    while !so(&harness.state().0) {
        assert!(started.elapsed().as_secs() < 60, "it did not come to be");
        std::thread::sleep(Duration::from_millis(5));
        harness.step();
    }
    harness.run();
}

#[test]
fn the_stages_lead_from_one_to_the_next() {
    let (mut wizard, fake, _) = alone("purchases-guide");
    // Nothing is left to look up.
    for goods in [Goods::Product, Goods::Pass] {
        for mut item in wizard.project().purchases.items(goods).clone() {
            item.robux = Some(100);
            wizard.set_sold(goods, item);
        }
    }
    let mut harness = at_purchases(wizard);
    harness.set_size([1000.0, 1000.0].into());
    harness.run();
    picture(&mut harness, "6-purchases-setup");
    // The first is open, with the pages it is done on.
    let secret = |harness: &egui_kittest::Harness<'_, State>, label| {
        harness
            .query_by_role_and_label(Role::PasswordInput, label)
            .is_some()
    };
    assert!(secret(&harness, "PayPal secret") && !secret(&harness, "Cloudflare token"));
    button(&harness, "Open PayPal's dashboard").click();
    harness.run();
    let pages = harness.state().1.pages.clone();
    assert_eq!(pages, ["https://developer.paypal.com/dashboard/"]);

    // A slow PayPal holds nothing up, and can be stopped.
    give_paypal(&mut harness.state_mut().0);
    harness.run();
    fake.servers.hold(true);
    button(&harness, "Check with PayPal").click();
    harness.step();
    harness.step();
    harness.get_by_label("Asking PayPal whether it knows you...");
    picture(&mut harness, "6-purchases-checking");
    for _ in 0..10 {
        let began = Instant::now();
        harness.step();
        assert!(began.elapsed() < Duration::from_secs(2), "a frame waited");
    }
    button(&harness, "Stop").click();
    frames_until(&mut harness, |wizard| wizard.setting_up().is_none());
    assert_eq!(
        harness.state().0.stands(Stage::Provider("paypal")),
        Stands::Given
    );
    fake.servers.hold(false);

    // Done, it folds shut and the next opens.
    button(&harness, "Check with PayPal").click();
    harness.step();
    frames_until(&mut harness, |wizard| wizard.setting_up().is_none());
    assert!(!secret(&harness, "PayPal secret") && secret(&harness, "Cloudflare token"));
    harness.get_by_label("Checked");
    picture(&mut harness, "6-purchases-host");
    let token = hosts::stand_in::token("cloudflare");
    harness.state_mut().0.set_host_field("token", token);
    harness.run();
    button(&harness, "Check with Cloudflare Workers").click();
    harness.step();
    frames_until(&mut harness, |wizard| wizard.setting_up().is_none());
    assert!(!secret(&harness, "Cloudflare token"));

    // The relay, held up half way and stopped, then put there.
    fake.servers.hold(true);
    button(&harness, "Deploy").click();
    harness.step();
    frames_until_words(&mut harness, "Checking the Cloudflare token...");
    picture(&mut harness, "6-purchases-deploying");
    button(&harness, "Stop").click();
    harness.step();
    harness.step();
    harness.get_by_label("Stopping after this request");
    fake.servers.hold(false);
    frames_until(&mut harness, |wizard| wizard.setting_up().is_none());
    assert!(has(&harness, "Stopped."));
    button(&harness, "Deploy").click();
    harness.step();
    frames_until(&mut harness, |wizard| wizard.setting_up().is_none());
    assert_eq!(harness.query_all_by_label("Checked").count(), 2);
    harness.get_by_label("Done");
    picture(&mut harness, "6-purchases-deployed");

    price(&mut harness.state_mut().0, 700);
    harness.run();
    harness.get_by_label("Out of date");
    button(&harness, "Deploy again");
    picture(&mut harness, "6-purchases-out-of-date");
}

fn frames_until_words(harness: &mut egui_kittest::Harness<'_, State>, words: &str) {
    let started = Instant::now();
    while !has(harness, words) {
        assert!(started.elapsed().as_secs() < 60, "never: {words}");
        std::thread::sleep(Duration::from_millis(5));
        harness.step();
    }
}

/// What Roblox answers names the stage's fault, with how many have it.
#[test]
fn the_fetch_names_its_fault() {
    let folder = common::folder("purchases-faults");
    let (mut wizard, fake) = wizard_on(&folder, SHOP);
    give_key(&mut wizard);
    fake.sell(Goods::Product, 71, "100 coins", 300);
    fake.sell(Goods::Product, 72, "50 gems", 90);
    fake.sell(Goods::Pass, 81, "Gold", 499);
    let mut fault = |wrong: &[(u64, Failure)]| {
        for (id, why) in wrong {
            fake.refuse(*id, Some(why.clone()));
        }
        let all = wizard.sold_to_look_up(true);
        wizard.look_up_sold(all).unwrap();
        wait(&mut wizard);
        for (id, _) in wrong {
            fake.refuse(*id, None);
        }
        let fault = fault_of(&wizard, Stage::Catalog);
        assert_eq!(
            wizard.notice,
            Some(Notice::Refused(fault.why.clone())),
            "the line at the bottom names it too"
        );
        (fault.short, fault.why)
    };
    let every = |why: Failure| [71, 72, 81].map(|id| (id, why.clone()));
    let (short, why) = fault(&[(81, Failure::MissingScope)]);
    assert_eq!(short, "Key lacks `game-pass:read`");
    assert!(why.contains("the experience `4321`"), "{why}");
    let (short, _) = fault(&every(Failure::MissingScope));
    assert_eq!(
        short,
        "Key lacks `developer-product:read` and `game-pass:read`"
    );
    let (short, _) = fault(&every(Failure::KeyRefused));
    assert_eq!(short, "API key refused");
    let (short, why) = fault(&every(Failure::NotPermitted(None)));
    assert_eq!(short, "Key is not for this experience");
    assert!(why.contains("Check the Experience id"), "{why}");
    let (short, why) = fault(&[(71, Failure::NotFound), (81, Failure::NotFound)]);
    assert_eq!(short, "2 of 3 not found in this experience");
    assert!(
        why.contains("developer product `71`, game pass `81`"),
        "{why}"
    );
    let (short, why) = fault(&every(Failure::NotFound));
    assert_eq!(short, "None of 3 found in this experience");
    assert!(why.contains("Check the Experience id"), "{why}");
    // The one that matters more goes first, and the other is told too.
    let (short, why) = fault(&[(71, Failure::NotFound), (81, Failure::MissingScope)]);
    assert_eq!(short, "Key lacks `game-pass:read`");
    assert!(why.contains("developer product `71`"), "{why}");
    let (short, _) = fault(&every(Failure::Network("no route".to_owned())));
    assert_eq!(short, "Roblox not reached");

    // The name is on the stage's line and the rest right under it, the permission as code.
    fault(&[(81, Failure::MissingScope), (72, Failure::NotFound)]);
    let harness = &mut at_purchases(wizard);
    harness.set_size([1000.0, 1200.0].into());
    harness.run();
    let name = harness.get_by_label("Key lacks game-pass:read").rect();
    let whys: Vec<_> = harness
        .query_all_by_label_contains("The API key lacks the permission")
        .map(|why| why.rect().top() - name.bottom())
        .collect();
    assert!(
        whys.iter().any(|below| (0.0..40.0).contains(below)),
        "{whys:?}"
    );
    picture(harness, "6-purchases-fault");
}

/// The icons looking up finds are downloaded with it, and one that cannot be had is no
/// fault of the project's.
#[test]
fn icons_come_with_the_details() {
    let (mut wizard, fake, file) = alone("purchases-icons");
    give_key(&mut wizard);
    fake.sell(Goods::Product, 72, "50 gems", 90);
    fake.sell(Goods::Pass, 81, "Gold", 499);
    fake.icon(Goods::Product, 72, 901);
    fake.icon(Goods::Pass, 81, 902);
    fake.give(901);
    let all = wizard.sold_to_look_up(false);
    wizard.look_up_sold(all).unwrap();
    wait(&mut wizard);
    assert_eq!(wizard.downloading_icons(), Some((0, 2)));
    common::wait_for_assets(&mut wizard);
    assert!(file.with_file_name("assets").join("901.png").is_file());
    assert_eq!(wizard.icon_failure(901), None);
    assert_eq!(wizard.icon_failure(902), Some(&Failure::NotFound));
    assert_eq!(wizard.stands(Stage::Catalog), Stands::Done(String::new()));
    let said = "Product details fetched. 1 icon could not be downloaded";
    assert!(matches!(&wizard.notice, Some(Notice::Done(text)) if text.starts_with(said)));
    let mut harness = at_purchases(wizard);
    harness.set_size([1000.0, 1500.0].into());
    harness.run();
    assert!(has(&harness, "Icon not downloaded"));
    picture(&mut harness, "6-purchases-icon");

    // Asked for again once it can be had.
    fake.give(902);
    let (wizard, _) = harness.state_mut();
    wizard.download_icons().unwrap();
    common::wait_for_assets(wizard);
    assert_eq!(wizard.icon_failure(902), None);
    harness.run();
    assert!(!has(&harness, "Icon not downloaded"));
    harness.get_by_label("Product details and icons fetched.");
}

/// Icons found before the project has a folder come once it is saved.
#[test]
fn icons_wait_for_the_project_to_be_saved() {
    let folder = common::folder("purchases-icons-later");
    let (mut wizard, fake) = wizard_on(&folder, SHOP);
    give_key(&mut wizard);
    fake.sell(Goods::Product, 71, "100 coins", 300);
    fake.icon(Goods::Product, 71, 901);
    fake.give(901);
    wizard.look_up_sold(vec![(Goods::Product, 71)]).unwrap();
    wait(&mut wizard);
    assert_eq!(wizard.downloading_icons(), None);
    wizard.save_as(&folder.join(project::FILE_NAME)).unwrap();
    assert!(!wizard.poll_sold());
    common::wait_for_assets(&mut wizard);
    assert!(folder.join("assets").join("901.png").is_file());
}

/// Nobody builds a single-player game that sells before its relay is there, unless they
/// chose that it sells nothing.
#[test]
fn next_waits_for_the_relay_or_the_choice_to_sell_nothing() {
    let (mut wizard, _, file) = alone("purchases-held");
    give_paypal(&mut wizard);
    let mut harness = at_purchases(wizard);
    let step = |harness: &egui_kittest::Harness<'_, State>| harness.state().0.step();
    let deploy = "Deploy the relay, or choose to sell nothing in the single-player game.";
    assert!(!harness.state().0.can_reach(Step::Build));
    button(&harness, "Next").click();
    harness.run();
    assert_eq!(step(&harness), Step::Purchases);
    harness.get_by_label(deploy);
    let shown = button(&harness, "Deploy").rect();
    assert!(shown.top() > 0.0 && shown.bottom() < 560.0, "{shown:?}");
    picture(&mut harness, "6-purchases-held");
    assert!(harness.state_mut().0.start_build().is_err());

    // Deployed it goes on, and out of date it does not.
    let (wizard, _) = harness.state_mut();
    wizard.set_host_field("token", hosts::stand_in::token("cloudflare"));
    wizard.deploy().unwrap();
    let doing = wizard.problem(Step::Purchases).unwrap();
    assert!(doing.contains("is being deployed"), "{doing}");
    wait_setup(wizard);
    assert_eq!(wizard.problem(Step::Purchases), None);
    assert!(wizard.can_reach(Step::Build));
    price(wizard, 450);
    harness.run();
    button(&harness, "Next").click();
    harness.run();
    assert_eq!(step(&harness), Step::Purchases);
    assert!(has(&harness, "The relay is out of date"));

    // Selling nothing there is asked for nothing, and is kept in the file.
    button(&harness, "Sell nothing in the single-player game").click();
    harness.run();
    assert!(!has(&harness, "The relay is out of date"));
    let (wizard, _) = harness.state_mut();
    assert_eq!(wizard.stages(), [Stage::Catalog]);
    wizard.save().unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("standalone = false"), "{text}");
    wizard.open(&file).unwrap();
    assert!(!wizard.project().purchases.sells_alone && !wizard.changed());
    wizard.go(Step::Purchases);
    harness.run();
    picture(&mut harness, "6-purchases-none-alone");
    button(&harness, "Next").click();
    harness.run();
    assert_eq!(step(&harness), Step::Build);
    let (wizard, _) = harness.state_mut();
    wizard.set_sells_alone(true);
    assert!(!wizard.can_reach(Step::Build));
}

/// A server sells by what PayPal was asked about: what it refuses stops the step, and a
/// PayPal that does not answer does not.
#[test]
fn a_hosted_game_waits_for_paypal_to_know_the_developer() {
    let (mut wizard, fake, file) = alone("purchases-hosted");
    choose(&mut wizard, false, true);
    give_paypal(&mut wizard);
    wizard.set_provider_field("paypal", "secret", "not-it");
    let problem = |wizard: &Wizard| wizard.problem(Step::Purchases).unwrap_or_default();
    assert!(problem(&wizard).starts_with("Check the PayPal account"));
    let check = |wizard: &mut Wizard| {
        wizard.check_stage(Stage::Provider("paypal")).unwrap();
        wait_setup(wizard);
    };
    check(&mut wizard);
    assert!(problem(&wizard).starts_with("PayPal does not know"));
    fake.servers.break_down(true);
    check(&mut wizard);
    assert_eq!(problem(&wizard), "");
    fake.servers.break_down(false);
    wizard.set_provider_field("paypal", "secret", "our-secret");
    assert_ne!(problem(&wizard), "");
    check(&mut wizard);
    assert_eq!(problem(&wizard), "");
    // Opened again it is not asked about again.
    wizard.save().unwrap();
    wizard.open(&file).unwrap();
    assert_eq!(wizard.stands(Stage::Provider("paypal")), Stands::Given);
    assert_eq!(problem(&wizard), "");
}

/// The step holds what is acted on: what is only to be read is in hover text.
#[test]
fn the_steps_are_numbered_from_one_and_hold_no_advice() {
    let (wizard, _, _) = alone("purchases-text");
    let mut harness = at_purchases(wizard);
    harness.set_size([1000.0, 2000.0].into());
    for mode in ["live", "sandbox"] {
        let (wizard, _) = harness.state_mut();
        wizard.set_provider_field("paypal", "mode", mode);
        harness.run();
        assert!(has(&harness, "1. Log in to PayPal's developer dashboard"));
        assert!(has(&harness, "2. Click Create App"));
        assert!(has(&harness, "3. Copy its client ID"));
    }
    for title in ["3. Relay host: Cloudflare Workers", "4. Deploy the relay"] {
        harness.get_by_label(title).click();
        harness.run();
    }
    harness
        .get_by_label("2. Names and prices from Roblox")
        .click();
    harness.run();
    for gone in [
        "business account that PayPal has",
        "going live",
        "a lost save",
        "never in the project file",
        "Free for up to",
        "This saves the project",
        "small program of yours",
        "real money, and pay in it",
        "`",
    ] {
        assert!(!has(&harness, gone), "{gone}");
    }
    for code in ["developer-product:read", "Workers Scripts: Edit"] {
        assert!(has(&harness, code), "{code}");
    }
    picture(&mut harness, "6-purchases-stages-dark");
    let state = std::mem::take(&mut harness.state_mut().0);
    let mut light = crate::screens::harness((state, TestDialogs::default()), Theme::Light);
    light.set_size([1000.0, 2000.0].into());
    light.run();
    light
        .get_by_label("2. Names and prices from Roblox")
        .click();
    light.run();
    picture(&mut light, "6-purchases-stages-light");
}
