//! Every combination of outputs and payment providers: what the wizard warns of, and that
//! each that may be built is built. And the setting up of Google Play.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use eframe::egui::Theme;
use egui_kittest::kittest::Queryable;
use placewright_pack::image::Effort;
use placewright_packager::project::FILE_NAME;
use placewright_payments::google_play::catalog::Prices;
use placewright_payments::google_play::stand_in::Google;
use placewright_payments::hosts;
use placewright_roles::Goods;
use placewright_wizard::{App, Notice, Stage, Stands, Step, Tick, Wizard};

use crate::common::{self, APPS};
use crate::screens::{harness, labelled, picture, State, TestDialogs};

const PAYPAL: &str = "paypal";
const GOOGLE: &str = "google-play";

const SHOP: &str = "local Market = game:GetService('MarketplaceService')\n\
    Market:PromptProductPurchase(player, 71)\n\
    Market:PromptProductPurchase(player, 72)\n\
    Market:PromptGamePassPurchase(player, 81)";

/// Which outputs are made.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Made {
    /// The single-player game for Windows, Linux and Android.
    alone: [bool; 3],
    client: [bool; 3],
    server: bool,
    browser: bool,
}

impl Made {
    fn all() -> Vec<Made> {
        let three = |bits: u32| [0, 1, 2].map(|at| bits >> at & 1 == 1);
        let mut all = Vec::new();
        for bits in 0..64 {
            for (server, browser) in [(false, false), (true, false), (true, true)] {
                all.push(Made {
                    alone: three(bits),
                    client: three(bits >> 3),
                    server,
                    browser,
                });
            }
        }
        all
    }

    fn is_none(self) -> bool {
        self == Made::default()
    }

    fn take(self, wizard: &mut Wizard) {
        wizard.set_android(self.alone[2], self.client[2]);
        wizard.set_standalone_platforms(self.alone[0], self.alone[1]);
        wizard.set_client_platforms(self.client[0], self.client[1]);
        wizard.set_server_platforms(self.server, self.server);
        wizard.set_browser(self.browser);
    }
}

fn choose(wizard: &mut Wizard, paypal: bool, google: bool) {
    let all = common::both().into_iter().zip([paypal, google]);
    let chosen: Vec<_> = all.filter(|(_, on)| *on).map(|(one, _)| one).collect();
    wizard.set_providers(&chosen);
}

/// A saved game for a computer and a phone that sells.
fn shop(folder: &Path) -> (Wizard, Arc<common::Fake>, Google) {
    let fake = common::Fake::new(&[]);
    let (services, google) = common::with_google(&fake, &folder.join("cache"));
    let mut wizard = Wizard::new();
    wizard.set_effort(Effort::Bare);
    wizard.set_services(services);
    wizard.start_new();
    let place = common::place_with_script(folder, "Shop.rbxlx", SHOP);
    wizard.add_place(&place).unwrap();
    wizard.set_coordinator("https://play.example.com:50000");
    wizard.set_app_ids(APPS[0], APPS[1]);
    for goods in [Goods::Product, Goods::Pass] {
        for mut item in wizard.project().purchases.items(goods).clone() {
            item.name = format!("Thing {}", item.id);
            item.robux = Some(300);
            wizard.set_sold(goods, item);
        }
    }
    wizard.save_as(&folder.join(FILE_NAME)).unwrap();
    (wizard, fake, google)
}

fn wait(wizard: &mut Wizard) {
    let started = Instant::now();
    while wizard.poll_setup() {
        assert!(started.elapsed().as_secs() < 60, "it did not end");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn give_google(wizard: &mut Wizard, folder: &Path) {
    let file = common::key_file(folder);
    wizard
        .give_key_file(GOOGLE, "service-account", &file)
        .unwrap();
    wizard.set_provider_field(GOOGLE, "licence-key", &common::LICENCE.public());
    let admin = common::admin_key_file(folder);
    wizard.give_store_key(GOOGLE, Some(&admin)).unwrap();
}

/// Gives both providers all they need, and deploys the relay.
fn give_all(wizard: &mut Wizard, folder: &Path) {
    choose(wizard, true, true);
    let everything = Made {
        alone: [true; 3],
        client: [true; 3],
        server: true,
        browser: true,
    };
    everything.take(wizard);
    for (key, given) in placewright_payments::stand_in::settings() {
        wizard.set_provider_field(PAYPAL, &key, &given);
    }
    wizard.set_host_field("token", hosts::stand_in::token("cloudflare"));
    give_google(wizard, folder);
    for name in [PAYPAL, GOOGLE] {
        wizard.check_stage(Stage::Provider(name)).unwrap();
        wait(wizard);
    }
    wizard.deploy().unwrap();
    wait(wizard);
    for step in [Step::Purchases, Step::Android] {
        assert_eq!(wizard.problem(step), None);
    }
}

/// Each kind of combination, with the whole of what is said of it.
#[test]
fn the_warnings_say_who_cannot_buy_and_what_to_do() {
    let folder = common::folder("combination-words");
    let (mut wizard, ..) = shop(&folder);
    let none = [false; 3];
    let (windows, android, both) = (
        [true, false, false],
        [false, false, true],
        [true, true, true],
    );
    let made = |alone, client, server, browser| Made {
        alone,
        client,
        server,
        browser,
    };
    let installed = "Google Play sells only in copies installed from Google Play. In an APK you \
                     hand out yourself nobody can buy but the testers you name there.";
    let no_phone = "Google Play is used by builds for Android alone, and none that sells is being \
                    made. Tick one in the Outputs step, or leave Google Play out.";
    let no_computer = "PayPal is used by builds for Windows, Linux and browsers alone, and none \
                       that sells is being made. Tick one in the Outputs step, or leave PayPal \
                       out.";
    let table: [(Made, (bool, bool), &[&str]); 14] = [
        // PayPal alone.
        (made(windows, none, false, false), (true, false), &[]),
        (made(none, none, true, false), (true, false), &[]),
        (made(both, both, true, true), (true, false), &[
            "Players of the single-player game for Android and the client for Android cannot buy \
             anything: PayPal does not sell there. Tick Google Play too to sell to them.",
        ]),
        (made(android, none, false, false), (true, false), &[
            "Players of the single-player game for Android cannot buy anything: PayPal does not \
             sell there. Tick Google Play too to sell to them.",
            no_computer,
        ]),
        // Google Play alone.
        (made(android, none, false, false), (false, true), &[installed]),
        (made(both, both, true, true), (false, true), &[
            "Players of the single-player game for Windows and Linux, the client for Windows and \
             Linux and the browser client cannot buy anything: Google Play does not sell there. \
             Tick PayPal too to sell to them.",
            installed,
        ]),
        (made(windows, none, false, false), (false, true), &[
            "Players of the single-player game for Windows cannot buy anything: Google Play does \
             not sell there. Tick PayPal too to sell to them.",
            no_phone,
        ]),
        (made(none, none, true, true), (false, true), &[
            "Players of the browser client cannot buy anything: Google Play does not sell there. \
             Tick PayPal too to sell to them.",
            no_phone,
        ]),
        (made(none, none, true, false), (false, true), &[no_phone]),
        // Both.
        (made(both, both, true, true), (true, true), &[installed]),
        (made(windows, none, false, false), (true, true), &[no_phone]),
        (made(none, windows, true, false), (true, true), &[no_phone]),
        (made(none, none, true, false), (true, true), &[no_phone]),
        (made(none, android, true, false), (true, true), &[no_computer, installed]),
    ];
    for (made, (paypal, google), says) in table {
        made.take(&mut wizard);
        choose(&mut wizard, paypal, google);
        assert_eq!(
            wizard.purchase_warnings(),
            says,
            "{made:?} {paypal} {google}"
        );
    }

    // A single-player game that sells nothing is nobody's loss.
    choose(&mut wizard, true, false);
    made(both, none, true, false).take(&mut wizard);
    assert_eq!(wizard.purchase_warnings().len(), 1);
    wizard.set_sells_alone(false);
    assert!(wizard.purchase_warnings().is_empty());
    choose(&mut wizard, false, true);
    assert_eq!(wizard.purchase_warnings(), [no_phone]);
    made(both, none, false, false).take(&mut wizard);
    assert!(wizard.purchase_warnings().is_empty());

    // One that cannot be chosen yet the developer is not told to choose.
    wizard.offer(&common::both()[..1]);
    wizard.set_sells_alone(true);
    choose(&mut wizard, true, false);
    let warnings = wizard.purchase_warnings();
    let ends = "PayPal does not sell there. Google Play, which does, is not available yet.";
    assert!(warnings[0].ends_with(ends), "{warnings:?}");
}

/// Every one of them warns of just those who cannot buy, and one of each kind is built.
#[test]
fn every_combination_warns_rightly() {
    // For each choice of providers: computers, phones or both, with no server and with one;
    // the browser client, with phones or without; and the server alone.
    assert_eq!(through_all("combination-kinds", false), 3 * 9);
}

#[test]
#[ignore = "573 builds take some four minutes: run it after a change to how outputs are made"]
fn every_combination_builds() {
    assert_eq!(through_all("combination-builds", true), 3 * 191);
}

/// Goes through every choice of outputs and providers, and gives how many were built.
fn through_all(folder: &str, builds_all: bool) -> usize {
    let root = common::folder(folder);
    let runtimes = common::runtimes(&root, false);
    common::with_android(&runtimes);
    let key = root.join("key");
    common::signing_key(&key);
    let started = Instant::now();
    let builds: usize = std::thread::scope(|scope| {
        let each = [(true, false), (false, true), (true, true)];
        let each = each.map(|(paypal, google)| {
            let (root, runtimes, key) = (&root, &runtimes, &key);
            scope.spawn(move || every_output(root, runtimes, key, (paypal, google), builds_all))
        });
        each.into_iter().map(|one| one.join().unwrap()).sum()
    });
    println!(
        "{builds} builds in {:.1} s",
        started.elapsed().as_secs_f64()
    );
    builds
}

fn every_output(
    root: &Path,
    runtimes: &Path,
    key: &Path,
    (paypal, google): (bool, bool),
    builds_all: bool,
) -> usize {
    let folder = root.join(format!("{paypal}-{google}"));
    std::fs::create_dir_all(&folder).unwrap();
    let (mut wizard, ..) = shop(&folder);
    wizard.set_runtimes(runtimes);
    wizard.set_signing_key_folder(key).unwrap();
    give_all(&mut wizard, &folder);
    choose(&mut wizard, paypal, google);
    let mut builds = 0;
    let mut kinds = BTreeSet::new();
    for made in Made::all() {
        made.take(&mut wizard);
        let what = format!("{made:?}, PayPal: {paypal}, Google Play: {google}");
        if made.is_none() {
            assert!(wizard.problem(Step::Outputs).is_some());
            continue;
        }
        let computer = |on: [bool; 3]| on[0] || on[1];
        let warnings = wizard.purchase_warnings().join("\n");
        let about = wizard.players_who_cannot_buy().unwrap_or_default();
        for (is_made, sold_to, name) in [
            (made.alone[0], paypal, "single-player game for Windows"),
            (computer(made.alone), paypal, "single-player game for"),
            (made.alone[2], google, "single-player game for Android"),
            (made.client[0], paypal, "client for Windows"),
            (made.client[2], google, "client for Android"),
            (made.browser, paypal, "browser client"),
        ] {
            if is_made && !sold_to {
                assert!(about.contains(name), "{what}: {about}");
            } else if name.ends_with("Android") || paypal {
                assert!(sold_to || !about.contains(name), "{what}: {about}");
            }
        }
        let on_computers = computer(made.alone) || computer(made.client) || made.browser;
        let on_phones = made.alone[2] || made.client[2];
        let cannot = (on_computers && !paypal) || (on_phones && !google);
        assert_eq!(!about.is_empty(), cannot, "{what}: {about}");
        let has = |words: &str| warnings.contains(words);
        assert_eq!(
            has("sells only in copies installed"),
            google && on_phones,
            "{what}"
        );
        assert_eq!(
            has("builds for Android alone"),
            google && !on_phones,
            "{what}"
        );
        // A server alone serves clients made elsewhere, whatever they run on.
        let for_any = made.server && !made.client.contains(&true) && !made.browser;
        let is_unused = paypal && !on_computers && on_phones && !for_any;
        assert_eq!(has("browsers alone"), is_unused, "{what}: {warnings}");

        for step in [Step::Outputs, Step::Purchases, Step::Android] {
            assert_eq!(wizard.problem(step), None, "{what}");
        }
        let kind = (on_computers, on_phones, made.server, made.browser);
        if !kinds.insert(kind) && !builds_all {
            continue;
        }
        wizard.save().unwrap();
        // What an earlier build made of an output that is not made now stays.
        let _ = std::fs::remove_dir_all(folder.join("build"));
        wizard.start_build().unwrap();
        common::wait_for_build(&mut wizard);
        let report = match wizard.build_report() {
            Some(Ok(report)) => report,
            other => panic!("{what}: {other:?}"),
        };
        // The packager finds the same players left out, and nothing else amiss.
        let skipped = &report.skipped;
        let left = skipped
            .iter()
            .filter(|why| why.contains("nothing can be bought"));
        assert_eq!(left.count() > 0, cannot, "{what}: {skipped:?}");
        let other = skipped.iter().find(|why| !why.contains("does not sell"));
        assert_eq!(other, None, "{what}");
        let out = &report.out;
        for (is_made, file) in [
            (made.alone[0], "single-player/windows/Shop.exe"),
            (made.alone[1], "single-player/linux/Shop-linux"),
            (made.alone[2], "android/Shop-single-player.apk"),
            (made.alone[2], "android/Shop-single-player.aab"),
            (made.client[0], "client/Shop.exe"),
            (made.client[1], "client/Shop-linux"),
            (made.client[2], "android/Shop-client.apk"),
            (made.client[2], "android/Shop-client.aab"),
            (made.server, "server/server.toml"),
            (made.server, "server/payments.toml"),
            (made.browser, "server/web/index.html"),
        ] {
            assert_eq!(out.join(file).is_file(), is_made, "{what}: {file}");
        }
        builds += 1;
    }
    builds
}

/// A provider that no output uses is asked for nothing and holds nothing up.
#[test]
fn what_is_asked_for_goes_by_the_outputs_each_provider_serves() {
    let folder = common::folder("combination-stages");
    let (mut wizard, ..) = shop(&folder);
    choose(&mut wizard, true, true);
    let (paypal, google) = (Stage::Provider(PAYPAL), Stage::Provider(GOOGLE));
    let (products, key) = (Stage::Products(GOOGLE), Stage::StoreKey(GOOGLE));
    let phone = [false, false, true];
    for (made, stages) in [
        (
            Made {
                alone: phone,
                ..Made::default()
            },
            (vec![], vec![key, google, products]),
        ),
        (
            Made {
                alone: [true; 3],
                ..Made::default()
            },
            (
                vec![paypal, Stage::Host, Stage::Relay],
                vec![key, google, products],
            ),
        ),
        (
            Made {
                client: [true, false, false],
                server: true,
                ..Made::default()
            },
            (vec![paypal], vec![]),
        ),
        (
            Made {
                client: phone,
                server: true,
                ..Made::default()
            },
            (vec![], vec![key, google, products]),
        ),
        // The client is made elsewhere, so there is no Android step for it.
        (
            Made {
                server: true,
                ..Made::default()
            },
            (vec![paypal, key, google, products], vec![]),
        ),
        (
            Made {
                client: phone,
                server: true,
                ..Made::default()
            },
            (vec![], vec![key, google, products]),
        ),
    ] {
        made.take(&mut wizard);
        let mut on_android = wizard.android_stages();
        on_android.retain(|stage| [google, products, key].contains(stage));
        assert_eq!((wizard.stages(), on_android), stages, "{made:?}");
    }
    // Hosted, Google is given the account's key, and the build waits for no answer of its.
    let problem = |wizard: &Wizard| {
        assert_eq!(wizard.problem(Step::Purchases), None);
        wizard.problem(Step::Android).unwrap_or_default()
    };
    assert!(problem(&wizard).starts_with("Give the Google service account key"));
    give_google(&mut wizard, &folder);
    assert_eq!(problem(&wizard), "");
    assert_eq!(wizard.stands(google), Stands::Given);
    let note = wizard.unconfirmed_on_android().unwrap();
    assert!(note.contains("has not confirmed the key for your server"));
    wizard.check_stage(google).unwrap();
    wait(&mut wizard);
    assert_eq!(wizard.unconfirmed_on_android(), None);
    // Alone it needs no account, only what Google's word is told by.
    Made {
        alone: phone,
        ..Made::default()
    }
    .take(&mut wizard);
    wizard.set_provider_field(GOOGLE, "service-account", "");
    assert_eq!(problem(&wizard), "");
    wizard.set_provider_field(GOOGLE, "licence-key", "");
    assert!(problem(&wizard).starts_with("Give the Google Play licence key"));
    wizard.set_sells_alone(false);
    assert_eq!(problem(&wizard), "");
    assert!(wizard.stages().is_empty() && !wizard.sells_through_play());

    // One let go and chosen again has what it was told, and the last one stays.
    wizard.set_sells_alone(true);
    give_google(&mut wizard, &folder);
    let before = wizard.project().purchases.clone();
    wizard.choose_provider(common::both()[1], false);
    assert!(wizard.paid(GOOGLE).is_none());
    wizard.choose_provider(common::both()[0], false);
    assert!(wizard.paid(PAYPAL).is_some());
    wizard.choose_provider(common::both()[1], true);
    assert_eq!(wizard.project().purchases, before);
}

/// The key file is taken by its path, and its text is nowhere but where secrets are kept.
#[test]
fn a_service_accounts_key_is_remembered_and_never_shown() {
    let folder = common::folder("combination-secret");
    let (mut wizard, ..) = shop(&folder);
    choose(&mut wizard, true, true);
    wizard.set_android(false, true);
    let given = |wizard: &Wizard, key: &str| {
        let paid = wizard.paid(GOOGLE).unwrap();
        paid.settings.get(key).cloned().unwrap_or_default()
    };
    // The apps' ids follow the outputs until another is typed.
    assert_eq!(given(&wizard, "app-id"), APPS[1]);
    wizard.set_android(true, true);
    assert_eq!(given(&wizard, "app-id"), APPS.join(", "));

    let secret = "MII-made-up-and-secret";
    for text in [
        "not JSON, and secret: MII-made-up-and-secret",
        "{\"type\": \"service_account\", \"client_email\": \"a@b.c\", \
         \"private_key\": \"MII-made-up-and-secret\"}",
    ] {
        let bad = folder.join("bad.json");
        std::fs::write(&bad, text).unwrap();
        let why = wizard
            .give_key_file(GOOGLE, "service-account", &bad)
            .unwrap_err();
        assert!(
            why.starts_with("bad.json will not do") && !why.contains(secret),
            "{why}"
        );
        assert_eq!(wizard.notice, Some(Notice::Refused(why)));
    }
    let gone = wizard.give_key_file(GOOGLE, "service-account", &folder.join("gone.json"));
    assert!(gone.unwrap_err().starts_with("gone.json cannot be read"));
    assert_eq!(given(&wizard, "service-account"), "");

    give_google(&mut wizard, &folder);
    let key = given(&wizard, "service-account");
    wizard.save().unwrap();
    let file = folder.join(FILE_NAME);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("providers = [\"paypal\", \"google-play\"]"),
        "{text}"
    );
    assert!(text.contains("[purchases.google-play]"), "{text}");
    assert!(
        !text.contains("service-account") && !text.contains("PRIVATE"),
        "{text}"
    );
    wizard.start_new();
    wizard.open(&file).unwrap();
    assert!(!wizard.changed());
    assert_eq!(given(&wizard, "service-account"), key);
    // It is as good once an app goes, and for an id typed by hand, which then stays.
    wizard.set_android(false, true);
    assert_eq!(given(&wizard, "app-id"), APPS[1]);
    assert_eq!(given(&wizard, "service-account"), key);
    wizard.set_provider_field(GOOGLE, "app-id", "com.studio.other");
    wizard.set_android(true, true);
    assert_eq!(given(&wizard, "app-id"), "com.studio.other");
    assert_eq!(given(&wizard, "service-account"), key);
}

fn done(wizard: &Wizard, stage: Stage) -> String {
    match wizard.stands(stage) {
        Stands::Done(said) => said,
        other => panic!("{other:?}"),
    }
}

#[test]
fn what_is_sold_is_sent_to_google_play_and_its_prices_stay_until_told() {
    let folder = common::folder("combination-send");
    let (mut wizard, _, google) = shop(&folder);
    choose(&mut wizard, true, true);
    wizard.set_standalone_platforms(false, false);
    wizard.set_android(true, false);
    let stage = Stage::Products(GOOGLE);
    assert!(matches!(wizard.stands(stage), Stands::Later(_)));
    assert!(wizard.send_products(GOOGLE, Prices::Keep).is_err());
    give_google(&mut wizard, &folder);
    assert!(matches!(wizard.stands(stage), Stands::Later(_)));
    wizard.set_ticked(&Tick::Released(App::Alone), true);
    assert_eq!(wizard.stands(stage), Stands::Given);
    wizard.send_products(GOOGLE, Prices::Keep).unwrap();
    assert!(
        wizard.check_stage(Stage::Provider(GOOGLE)).is_err(),
        "one at a time"
    );
    wait(&mut wizard);
    assert_eq!(done(&wizard, stage), "3 new, 0 changed, 0 as before.");
    let price = |id: &str| {
        let product = google.product(APPS[0], id).unwrap();
        let prices = &product["purchaseOptions"][0]["regionalPricingAndAvailabilityConfigs"];
        let mut prices = prices.as_array().unwrap().iter();
        let us = prices.find(|one| one["regionCode"] == "US").unwrap();
        us["price"]["units"].as_str().unwrap().to_owned()
    };
    assert_eq!(price("product_71"), "3");

    let mut item = wizard.project().purchases.items(Goods::Product)[0].clone();
    item.robux = Some(900);
    wizard.set_sold(Goods::Product, item);
    assert_eq!(wizard.stands(stage), Stands::Behind);
    wizard.send_products(GOOGLE, Prices::Keep).unwrap();
    wait(&mut wizard);
    assert_eq!(
        done(&wizard, stage),
        "0 new, 0 changed, 3 as before. Prices that were there stay."
    );
    assert_eq!(price("product_71"), "3");
    wizard.send_products(GOOGLE, Prices::Reset).unwrap();
    wait(&mut wizard);
    assert_eq!(price("product_71"), "9");

    // One refused is named, and a service that is down says so.
    google.refuses("product_73");
    *wizard.typed_sold() = (Goods::Product, "73".to_owned());
    wizard.add_sold().unwrap();
    let mut item = wizard.project().purchases.items(Goods::Product)[2].clone();
    item.robux = Some(10);
    wizard.set_sold(Goods::Product, item);
    wizard.send_products(GOOGLE, Prices::Keep).unwrap();
    wait(&mut wizard);
    let Stands::Wrong(fault) = wizard.stands(stage) else {
        panic!("{:?}", wizard.stands(stage));
    };
    assert_eq!(fault.short, "1 of 4 refused");
    assert!(fault.why.contains("`product_73`"), "{}", fault.why);
    google.break_down(true);
    wizard.send_products(GOOGLE, Prices::Keep).unwrap();
    wait(&mut wizard);
    assert!(matches!(wizard.stands(stage), Stands::Wrong(fault) if fault.short.contains("Google")));
    // None of it stops the game from being built.
    assert_eq!(wizard.problem(Step::Purchases), None);
}

fn has(harness: &egui_kittest::Harness<'_, State>, words: &str) -> bool {
    harness.query_all_by_label_contains(words).next().is_some()
}

/// Walks the step with both providers, and draws it.
#[test]
fn both_providers_are_set_up_on_the_step() {
    let folder = common::folder("combination-screens");
    let (mut wizard, ..) = shop(&folder);
    wizard.set_android(true, false);
    wizard.go(Step::Purchases);
    assert_eq!(wizard.step(), Step::Purchases);
    let mut harness = harness((wizard, TestDialogs::default()), Theme::Dark);
    harness.run();
    assert!(has(&harness, "Tick Google Play too to sell to them."));
    picture(&mut harness, "6-purchases-paypal-alone");
    labelled(&harness, Role::CheckBox, "Google Play").click();
    harness.run();
    assert!(!has(&harness, "cannot buy anything"));
    picture(&mut harness, "6-purchases-both");
    labelled(&harness, Role::CheckBox, "PayPal").click();
    harness.run();
    assert!(has(&harness, "Tick PayPal too to sell to them."));
    labelled(&harness, Role::CheckBox, "Google Play").click();
    harness.run();
    assert!(
        harness.state().0.paid(GOOGLE).is_some(),
        "the last one stays"
    );

    // What Google Play needs is in a step of its own, which the line leads to.
    labelled(&harness, Role::CheckBox, "PayPal").click();
    harness.set_size([720.0, 480.0].into());
    harness.run();
    picture(&mut harness, "6-purchases-both-small");

    // One that is still to come is shown, and cannot be chosen.
    let (wizard, _) = harness.state_mut();
    wizard.offer(&common::both()[..1]);
    choose(wizard, true, false);
    harness.set_size([1000.0, 660.0].into());
    harness.run();
    labelled(&harness, Role::CheckBox, "Google Play (not available yet)").click();
    harness.run();
    assert!(harness.state().0.paid(GOOGLE).is_none());
    assert!(has(&harness, "is not available yet."));
    picture(&mut harness, "6-purchases-one-to-come");
}
