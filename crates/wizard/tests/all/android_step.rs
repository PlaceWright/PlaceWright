//! The Android step: which stages a game has, what each leads to and remembers, and how each
//! looks before and after it is done. Every id and key here is made up.

use std::path::Path;
use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use eframe::egui::Theme;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use placewright_pack::image::Effort;
use placewright_packager::project::{StorePage, FILE_NAME};
use placewright_payments::google_play::catalog::Prices;
use placewright_payments::google_play::stand_in::{self, Google};
use placewright_roles::Goods;
use placewright_testkeys::RsaKey;
use placewright_wizard::{App, Notice, Stage, Stands, Step, Tick, Wizard};

use crate::common::{self, APPS};
use crate::screens::{button, harness, labelled, picture, State, TestDialogs};

const GOOGLE: &str = "google-play";
const SERVER: &str = "https://play.example.com:50000";
const PAGES: [&str; 2] = [
    "https://play.google.com/console/u/0/developers/123/app/456",
    "https://play.google.com/console/u/0/developers/123/app/789",
];
const CLIENT_ID: &str = "1-desktop.apps.googleusercontent.com";
const WEB_ID: &str = "1-web.apps.googleusercontent.com";

/// What a game for Android is.
#[derive(Clone, Copy, Debug)]
struct Kind {
    alone: bool,
    client: bool,
    on_play: bool,
    login: bool,
    sells: bool,
}

impl Kind {
    const ALL: Kind = Kind {
        alone: true,
        client: true,
        on_play: true,
        login: true,
        sells: true,
    };

    fn take(self, wizard: &mut Wizard) {
        wizard.set_android(self.alone, self.client);
        wizard.set_server_platforms(false, self.client);
        wizard.set_publishes_on_play(self.on_play);
        let mut logins = wizard.project().logins.clone();
        logins.google = self.login;
        wizard.set_logins(logins);
        let all = common::both();
        // With PayPal alone nobody can buy in the app, and nothing of Google's is needed.
        wizard.set_providers(if self.sells { &all } else { &all[..1] });
    }
}

/// A saved game for Android alone, which sells two things, with a stand-in of Google.
pub fn game(folder: &Path) -> (Wizard, Google) {
    let fake = common::Fake::new(&[]);
    let (services, google) = common::with_google(&fake, &folder.join("cache"));
    let mut wizard = Wizard::new();
    wizard.set_effort(Effort::Bare);
    wizard.set_services(services);
    wizard.start_new();
    let sells = "local Market = game:GetService('MarketplaceService')\n\
                 Market:PromptProductPurchase(player, 71)\n\
                 Market:PromptGamePassPurchase(player, 81)";
    let place = common::place_with_script(folder, "Space Race.rbxlx", sells);
    wizard.add_place(&place).unwrap();
    wizard.set_coordinator(SERVER);
    wizard.set_standalone_platforms(false, false);
    wizard.set_client_platforms(false, false);
    wizard.set_server_platforms(false, true);
    for goods in [Goods::Product, Goods::Pass] {
        for mut item in wizard.project().purchases.items(goods).clone() {
            item.name = format!("Thing {}", item.id);
            item.robux = Some(300);
            wizard.set_sold(goods, item);
        }
    }
    (wizard, google)
}

pub fn save(wizard: &mut Wizard, folder: &Path) {
    wizard.save_as(&folder.join(FILE_NAME)).unwrap();
}

pub fn wait(wizard: &mut Wizard) {
    let started = Instant::now();
    while wizard.poll_setup() {
        assert!(started.elapsed().as_secs() < 60, "it did not end");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn give_server_key(wizard: &mut Wizard, folder: &Path) {
    let file = common::key_file(folder);
    wizard
        .give_key_file(GOOGLE, "service-account", &file)
        .unwrap();
}

fn give_logins(wizard: &mut Wizard) {
    let mut logins = wizard.project().logins.clone();
    logins.google_client = Some(CLIENT_ID.to_owned());
    logins.google_secret = Some("GOCSPX-made-up".to_owned());
    logins.google_web_client = Some(WEB_ID.to_owned());
    wizard.set_logins(logins);
}

#[test]
fn each_game_has_the_stages_it_needs_and_no_others() {
    let folder = common::folder("android-stages");
    let (mut wizard, _) = game(&folder);
    wizard.set_app_ids(APPS[0], APPS[1]);
    for bits in 0..32 {
        let is = |at: u32| bits >> at & 1 == 1;
        let kind = Kind {
            alone: is(0),
            client: is(1),
            on_play: is(2),
            login: is(3),
            sells: is(4),
        };
        kind.take(&mut wizard);
        let stages = wizard.android_stages();
        let is_made = kind.alone || kind.client;
        assert_eq!(wizard.steps().contains(&Step::Android), is_made, "{kind:?}");
        if !is_made {
            assert!(stages.is_empty(), "{kind:?}");
            continue;
        }
        // A game that sells through Google Play is there, whatever was answered.
        let on_play = kind.on_play || kind.sells;
        assert_eq!(wizard.publishes_on_play(), on_play, "{kind:?}");
        let wanted = [
            (true, Stage::App),
            (on_play, Stage::PlayApp),
            (kind.login, Stage::GoogleClients),
            (kind.sells, Stage::Payout),
            (on_play, Stage::StoreKey(GOOGLE)),
            (kind.sells, Stage::Provider(GOOGLE)),
            (on_play, Stage::PlayTest),
            (kind.login, Stage::AndroidClients),
            (kind.sells, Stage::Products(GOOGLE)),
            (on_play, Stage::Policy),
            (on_play, Stage::StorePage),
            (on_play, Stage::GoPublic),
        ];
        let wanted = wanted.into_iter().filter(|(is, _)| *is);
        let wanted: Vec<_> = wanted.map(|(_, stage)| stage).collect();
        assert_eq!(stages, wanted, "{kind:?}");
        // The server's key is asked for only if a server sells.
        if kind.sells {
            let fields = wizard.provider_fields(GOOGLE);
            let has = |key: &str| fields.iter().any(|field| field.key == key);
            assert_eq!(has("service-account"), kind.client, "{kind:?}");
            assert_eq!(has("licence-key"), kind.alone, "{kind:?}");
        }
        // None of it is in two steps.
        assert!(!wizard.stages().contains(&Stage::Provider(GOOGLE)));
        assert!(!wizard.stages().contains(&Stage::StoreKey(GOOGLE)));
        assert!(!wizard.stages().contains(&Stage::Products(GOOGLE)));
        // What can never change is asked first, and then a build makes the rest.
        wizard.set_ticked(&Tick::Ids, false);
        assert!(wizard.android_left().starts_with("Next: Your app."));
        wizard.set_ticked(&Tick::Ids, true);
        let (left, more) = (wizard.android_left(), on_play || kind.login);
        let starts = if more { "Next: " } else { "Now build the game" };
        assert!(left.starts_with(starts), "{kind:?}: {left}");
    }
}

/// A project file from before there was this step.
#[test]
fn an_older_project_opens_with_everything_in_its_new_place() {
    let folder = common::folder("android-older");
    let (mut wizard, _) = game(&folder);
    save(&mut wizard, &folder);
    let file = folder.join(FILE_NAME);
    let text = std::fs::read_to_string(&file).unwrap();
    let outputs = text.find("[outputs]").unwrap();
    let rest = text[outputs + 1..].find("\n[").map(|at| outputs + 1 + at);
    let after = rest.map_or("", |at| &text[at..]);
    let text = format!(
        "{}[outputs]\nstandalone = true\nstandalone-windows = false\nstandalone-linux = false\n\
         standalone-android = true\nclient = true\nclient-windows = false\nclient-linux = false\n\
         client-android = true\nserver = true\n{after}",
        &text[..outputs]
    );
    std::fs::write(&file, text).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    let text = match text.contains("[android]") {
        true => panic!("{text}"),
        false => format!(
            "{text}\n[android]\nstandalone-app-id = \"{}\"\nclient-app-id = \"{}\"\nbuild-number \
             = 7\n",
            APPS[0], APPS[1]
        ),
    };
    std::fs::write(&file, text).unwrap();
    wizard.open(&file).unwrap();
    Kind::ALL.take(&mut wizard);
    give_logins(&mut wizard);
    give_server_key(&mut wizard, &folder);
    wizard.set_provider_field(GOOGLE, "licence-key", &common::LICENCE.public());
    wizard.save().unwrap();

    wizard.start_new();
    wizard.open(&file).unwrap();
    assert!(!wizard.changed());
    assert_eq!(wizard.app_id(App::Alone).as_deref(), Some(APPS[0]));
    assert_eq!(wizard.app_id(App::Client).as_deref(), Some(APPS[1]));
    assert_eq!(wizard.project().android.build, 7);
    // One who sells there publishes there, though no older project says so.
    wizard.set_publishes_on_play(false);
    assert!(wizard.publishes_on_play());
    assert_eq!(
        wizard.stands(Stage::GoogleClients),
        Stands::Part(2, 3),
        "only who may log in is left to tick"
    );
    // Its one key is the server's, and the other is still to be given.
    let paid = wizard.paid(GOOGLE).unwrap();
    assert!(paid.settings.get("service-account").is_some());
    assert!(!wizard.has_store_key(GOOGLE));
    assert_eq!(wizard.stands(Stage::Provider(GOOGLE)), Stands::Given);
    assert_eq!(wizard.stands(Stage::StoreKey(GOOGLE)), Stands::ToDo);
    assert_eq!(wizard.problem(Step::Android), None);
}

#[test]
fn what_was_done_by_hand_is_remembered_and_not_in_the_project() {
    let folder = common::folder("android-notes-kept");
    let (mut wizard, _) = game(&folder);
    wizard.set_app_ids(APPS[0], APPS[1]);
    Kind {
        sells: false,
        ..Kind::ALL
    }
    .take(&mut wizard);
    common::signing_key(&folder.join("android-key"));
    save(&mut wizard, &folder);
    wizard.go(Step::Android);
    let print = ["C1"; 20].join(":");
    wizard.set_console_page(App::Alone, PAGES[0]).unwrap();
    assert!(wizard.set_console_page(App::Client, PAGES[0]).is_err());
    assert!(wizard
        .set_console_page(App::Client, "https://example.com/")
        .is_err());
    wizard.set_ticked(&Tick::Backup, true);
    wizard.set_ticked(&Tick::Made(App::Client), true);
    wizard.set_ticked(&Tick::Branding, true);
    wizard.add_play_print(App::Client, &print).unwrap();
    wizard.set_ticked(&Tick::Client(App::Client, print.clone()), true);
    wizard.save().unwrap();

    let file = folder.join(FILE_NAME);
    let text = std::fs::read_to_string(&file).unwrap();
    for hidden in ["play.google.com", "C1:C1", "backup", "publish"] {
        assert!(!text.contains(hidden), "{hidden}: {text}");
    }
    wizard.start_new();
    assert!(!wizard.publishes_on_play());
    wizard.open(&file).unwrap();
    assert!(!wizard.changed() && wizard.publishes_on_play());
    assert_eq!(wizard.console_page(App::Alone), Some(PAGES[0]));
    assert_eq!(wizard.stands(Stage::App), Stands::Done(String::new()));
    assert_eq!(wizard.stands(Stage::PlayApp), Stands::Done(String::new()));
    assert!(wizard.is_ticked(&Tick::Branding));
    let clients = wizard.android_clients();
    let of_play: Vec<_> = clients.iter().filter(|one| one.of_play).collect();
    assert_eq!(clients.len(), 3);
    assert_eq!((of_play[0].app, &of_play[0].sha1), (App::Client, &print));
    assert!(wizard.is_ticked(&Tick::Client(App::Client, print)));

    // The buttons go to the page of that app, and to a list where its page is not known.
    let address = "https://play.google.com/console/developers/app/tracks/internal-testing";
    assert_eq!(
        wizard.own_page(address, Some(App::Alone)),
        format!("{}/tracks/internal-testing", PAGES[0])
    );
    assert_eq!(wizard.own_page(address, Some(App::Client)), address);
    let content = "https://play.google.com/console/app/app-content/summary";
    assert_eq!(
        wizard.own_page(content, Some(App::Alone)),
        format!("{}/app-content/summary", PAGES[0])
    );
    // Ticks are of an app: another id has none.
    wizard.set_app_ids("com.studio.another", APPS[1]);
    assert!(!wizard.is_ticked(&Tick::Made(App::Alone)));

    // Nothing that is not done yet stands in the way of a build.
    assert_eq!(
        wizard.stands(Stage::GoPublic),
        Stands::Later("After you have tried it")
    );
}

#[test]
fn ids_and_numbers_come_by_themselves() {
    let folder = common::folder("android-by-itself");
    let runtimes = common::runtimes(&folder, false);
    common::with_android(&runtimes);
    let (mut wizard, _) = game(&folder);
    wizard.set_runtimes(&runtimes);
    wizard.set_name("Space Race 2");
    wizard.set_android(true, true);
    wizard.set_providers(&common::both()[..1]);
    wizard.set_sells_alone(false);
    wizard.set_server_platforms(false, false);
    wizard.go(Step::Android);
    let ids = |wizard: &Wizard| [App::Alone, App::Client].map(|app| wizard.app_id(app).unwrap());
    assert_eq!(
        ids(&wizard),
        ["com.spacerace2.game", "com.spacerace2.online"]
    );
    assert_eq!(wizard.problem(Step::Android), None);
    // One that was given stays.
    wizard.set_app_ids(APPS[0], "");
    wizard.go(Step::Outputs);
    wizard.go(Step::Android);
    assert_eq!(ids(&wizard), [APPS[0], "com.spacerace2.online"]);

    wizard.set_publishes_on_play(true);
    save(&mut wizard, &folder);
    let build = |wizard: &mut Wizard| {
        wizard.start_build().unwrap();
        common::wait_for_build(wizard);
        assert!(wizard.build_report().unwrap().is_ok());
        wizard.project().android.build
    };
    assert_eq!(
        wizard.stands(Stage::PlayTest),
        Stands::Later("After the build")
    );
    assert_eq!(build(&mut wizard), 1, "nobody has the first yet");
    assert!(wizard.is_built(App::Alone));
    assert_eq!(wizard.stands(Stage::PlayTest), Stands::ToDo);
    wizard.set_ticked(&Tick::Released(App::Alone), true);
    assert_eq!(wizard.project().android.build, 2);
    assert!(!wizard.changed());
    assert_eq!(build(&mut wizard), 3);
    let text = std::fs::read_to_string(folder.join(FILE_NAME)).unwrap();
    assert!(text.contains("build-number = 3"), "{text}");
}

/// Both keys are asked for apart, each is tried for what it is to do, and one that is for
/// both is warned of.
#[test]
fn each_key_is_checked_for_what_it_is_for() {
    let folder = common::folder("android-two-keys");
    let (mut wizard, google) = game(&folder);
    wizard.set_app_ids(APPS[0], APPS[1]);
    Kind::ALL.take(&mut wizard);
    give_logins(&mut wizard);
    wizard.set_provider_field(GOOGLE, "licence-key", &common::LICENCE.public());
    save(&mut wizard, &folder);
    let (key, server) = (Stage::StoreKey(GOOGLE), Stage::Provider(GOOGLE));
    let check = |wizard: &mut Wizard, stage: Stage| {
        wizard.check_stage(stage).unwrap();
        wait(wizard);
        wizard.stands(stage)
    };
    let admin = common::admin_key_file(&folder);
    wizard.give_store_key(GOOGLE, Some(&admin)).unwrap();
    give_server_key(&mut wizard, &folder);
    assert_eq!(wizard.shares_store_key(GOOGLE), None);
    assert!(matches!(check(&mut wizard, key), Stands::Done(_)));
    assert!(matches!(check(&mut wizard, server), Stands::Done(_)));
    // It is remembered, as is the key, and neither is in the file.
    let file = folder.join(FILE_NAME);
    wizard.save().unwrap();
    wizard.start_new();
    wizard.open(&file).unwrap();
    assert!(wizard.has_store_key(GOOGLE));
    assert_eq!(wizard.stands(key), Stands::Done(String::new()));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("gserviceaccount") && !text.contains("PRIVATE"));

    // The steps lead to the project the keys are of.
    let page = "https://console.cloud.google.com/auth/clients";
    assert_eq!(
        wizard.own_page(page, None),
        format!("{page}?project=a-project")
    );

    // An account that is no Admin makes no products, and says what to do.
    google.allows(stand_in::ADMIN, true, false);
    let Stands::Wrong(fault) = check(&mut wizard, key) else {
        panic!("{:?}", wizard.stands(key));
    };
    assert!(fault.why.contains("Admin"), "{}", fault.why);
    // A server's that could change prices is warned of, and holds nothing up.
    google.allows(stand_in::EMAIL, true, true);
    let Stands::Warned(fault) = check(&mut wizard, server) else {
        panic!("{:?}", wizard.stands(server));
    };
    assert!(fault.why.contains("change prices"), "{}", fault.why);
    assert_eq!(wizard.problem(Step::Android), None);
    // So is the same account for both, before anything is asked.
    let same = common::key_file(&folder);
    wizard.give_store_key(GOOGLE, Some(&same)).unwrap();
    assert_eq!(wizard.shares_store_key(GOOGLE), Some(fault.why.as_str()));

    wizard.give_store_key(GOOGLE, None).unwrap();
    assert_eq!(wizard.stands(key), Stands::ToDo);
    wizard.open(&file).unwrap();
    assert!(!wizard.has_store_key(GOOGLE), "forgotten for good");
}

/// Whether any of these bytes are in those.
fn holds(all: &[u8], part: &[u8]) -> bool {
    all.windows(part.len()).any(|at| at == part)
}

/// The key that may change the apps stays with the developer: nothing that is made has it.
#[test]
fn no_build_has_the_key_that_makes_products() {
    let folder = common::folder("android-key-stays");
    let runtimes = common::runtimes(&folder, false);
    common::with_android(&runtimes);
    let (mut wizard, _) = game(&folder);
    wizard.set_runtimes(&runtimes);
    wizard.set_app_ids(APPS[0], APPS[1]);
    Kind::ALL.take(&mut wizard);
    wizard.set_providers(&common::both()[1..]);
    give_logins(&mut wizard);
    wizard.set_provider_field(GOOGLE, "licence-key", &common::LICENCE.public());
    give_server_key(&mut wizard, &folder);
    // A key of its own, so that what is found of it is not the server's.
    let own = RsaKey::make().pem();
    let given = folder.join("given");
    std::fs::create_dir_all(&given).unwrap();
    let file = given.join("wizard-key.json");
    std::fs::write(&file, stand_in::key_file_of(stand_in::ADMIN, &own)).unwrap();
    wizard.give_store_key(GOOGLE, Some(&file)).unwrap();
    save(&mut wizard, &folder);
    wizard.check_stage(Stage::Provider(GOOGLE)).unwrap();
    wait(&mut wizard);
    wizard.start_build().unwrap();
    common::wait_for_build(&mut wizard);
    let report = wizard.build_report().unwrap().as_ref().unwrap();
    let out = report.out.clone();
    let log = format!("{:?} {:?}", report.lines, report.skipped);

    let middle = own.lines().nth(5).unwrap().to_owned();
    let secrets = [middle.as_str(), stand_in::ADMIN, "store-service-account"];
    let mut made = common::files(&out);
    made.insert(
        "the project file".to_owned(),
        std::fs::read(folder.join(FILE_NAME)).unwrap(),
    );
    made.insert("the log".to_owned(), log.into_bytes());
    made.insert(
        "the notice".to_owned(),
        format!("{:?}", wizard.notice).into_bytes(),
    );
    for (name, bytes) in common::files(&folder.join("cache").join("android-notes")) {
        made.insert(format!("the notes {name}"), bytes);
    }
    for (name, bytes) in &made {
        for secret in secrets {
            assert!(!holds(bytes, secret.as_bytes()), "{secret} is in {name}");
        }
    }
    // The server's is where it belongs, which shows that one would be found.
    let server = made
        .iter()
        .filter(|(_, bytes)| holds(bytes, stand_in::EMAIL.as_bytes()));
    let server: Vec<_> = server.map(|(name, _)| name.as_str()).collect();
    assert_eq!(server, ["server/payments.toml"]);
}

/// A policy that was written, read, and put at an address.
pub fn give_policy(wizard: &mut Wizard) {
    wizard.set_store_page(StorePage {
        developer: Some("A Studio".to_owned()),
        contact: Some("help@example.com".to_owned()),
        privacy_policy: Some("https://example.com/privacy".to_owned()),
        ..StorePage::default()
    });
    wizard.write_policy().unwrap();
    wizard.set_ticked(&Tick::PolicyRead, true);
}

pub fn frames_until_idle(harness: &mut Harness<'_, State>) {
    let started = Instant::now();
    while harness.state().0.setting_up().is_some() {
        assert!(started.elapsed().as_secs() < 60, "it did not end");
        std::thread::sleep(Duration::from_millis(2));
        harness.step();
    }
    harness.run();
}

pub fn has(harness: &Harness<'_, State>, words: &str) -> bool {
    harness.query_all_by_label_contains(words).next().is_some()
}

/// Every step's tab is in the window.
fn has_all_tabs(harness: &Harness<'_, State>) {
    let steps = harness.state().0.steps();
    assert_eq!(steps.len(), 8);
    let title = format!("8. {}", steps[7].title());
    let tab = button(harness, &title).rect();
    let window = harness.ctx.content_rect();
    assert!(window.contains_rect(tab), "{tab:?} is not in {window:?}");
}

/// Draws every stage by itself, in a window tall enough for all of it.
fn draw_stages(wizard: Wizard, when: &str) -> Wizard {
    let stages = wizard.android_stages();
    let mut harness = harness((wizard, TestDialogs::default()), Theme::Dark);
    harness.run();
    picture(&mut harness, &format!("7-android-{when}"));
    harness.set_size([1000.0, 2400.0].into());
    harness.run();
    let words = |harness: &Harness<'_, State>| harness.query_all_by_label_contains(" ").count();
    let titles: Vec<_> = stages
        .iter()
        .enumerate()
        .map(|(at, stage)| format!("{}. {}", at + 1, harness.state().0.stage_title(*stage)))
        .collect();
    // A click turns a stage over, and one that is open has more to read.
    let turn = |harness: &mut Harness<'_, State>, title: &str, open: bool| {
        let before = words(harness);
        for _ in 0..2 {
            harness.get_all_by_label(title).next().unwrap().click();
            harness.run();
            if (words(harness) > before) == open && words(harness) != before {
                return;
            }
        }
    };
    for title in &titles {
        turn(&mut harness, title, false);
    }
    for (at, title) in titles.iter().enumerate() {
        turn(&mut harness, title, true);
        picture(&mut harness, &format!("7-android-{when}-{:02}", at + 1));
        turn(&mut harness, title, false);
    }
    harness.set_size([720.0, 480.0].into());
    harness.run();
    has_all_tabs(&harness);
    picture(&mut harness, &format!("7-android-{when}-small"));
    let (wizard, _) = std::mem::take(harness.state_mut());
    wizard
}

/// Goes through all of it as a developer would, and draws each stage before and after.
#[test]
fn every_stage_is_drawn_before_and_after_it_is_done() {
    let folder = common::folder("android-screens");
    let runtimes = common::runtimes(&folder, false);
    common::with_android(&runtimes);
    let (mut wizard, _google) = game(&folder);
    wizard.set_runtimes(&runtimes);
    wizard.set_android(true, true);
    Kind::ALL.take(&mut wizard);
    wizard.set_providers(&common::both()[1..]);
    save(&mut wizard, &folder);
    wizard.go(Step::Android);
    wizard.set_app_ids(APPS[0], APPS[1]);
    let mut wizard = draw_stages(wizard, "before");

    for (app, page) in [App::Alone, App::Client].into_iter().zip(PAGES) {
        wizard.set_console_page(app, page).unwrap();
    }
    give_logins(&mut wizard);
    for tick in [Tick::Branding, Tick::Payments, Tick::LicenceTesters] {
        wizard.set_ticked(&tick, true);
    }
    wizard.set_provider_field(GOOGLE, "licence-key", &common::LICENCE.public());
    give_server_key(&mut wizard, &folder);
    let admin = common::admin_key_file(&folder);
    wizard.give_store_key(GOOGLE, Some(&admin)).unwrap();
    for stage in [Stage::StoreKey(GOOGLE), Stage::Provider(GOOGLE)] {
        wizard.check_stage(stage).unwrap();
        wait(&mut wizard);
    }
    wizard.save().unwrap();
    wizard.start_build().unwrap();
    common::wait_for_build(&mut wizard);
    assert!(wizard.build_report().unwrap().is_ok());
    wizard.go(Step::Android);
    wizard.set_ticked(&Tick::Backup, true);
    let mut wizard = draw_stages(wizard, "built");

    for app in [App::Alone, App::Client] {
        wizard.set_ticked(&Tick::Released(app), true);
        wizard.set_ticked(&Tick::Testers(app), true);
        wizard.set_ticked(&Tick::Installed(app), true);
        let pair = if app == App::Alone { "C1" } else { "D2" };
        wizard.add_play_print(app, &[pair; 20].join(":")).unwrap();
    }
    for client in wizard.android_clients() {
        wizard.set_ticked(&Tick::Client(client.app, client.sha1), true);
    }
    wizard.send_products(GOOGLE, Prices::Keep).unwrap();
    wait(&mut wizard);
    give_policy(&mut wizard);
    for app in [App::Alone, App::Client] {
        for tick in [
            Tick::Listing(app),
            Tick::Questions(app),
            Tick::ClosedTest(app),
            Tick::Public(app),
        ] {
            wizard.set_ticked(&tick, true);
        }
    }
    assert_eq!(wizard.android_left(), "Everything here is done.");
    for stage in wizard.android_stages() {
        let stands = wizard.stands(stage);
        match stage {
            // There is always another update, and it nags for none.
            Stage::PublicUpdate => {
                assert_eq!(stands, Stands::Later("When you have an update"));
            }
            _ => assert!(matches!(stands, Stands::Done(_)), "{stage:?}"),
        }
    }
    draw_stages(wizard, "done");
}

/// The step by hand: its question, its fields, what it copies and opens, and its checks.
#[test]
fn a_developer_goes_through_the_step_by_hand() {
    let folder = common::folder("android-by-hand");
    let (mut wizard, google) = game(&folder);
    wizard.set_android(true, false);
    wizard.set_server_platforms(false, false);
    wizard.set_app_ids(APPS[0], "");
    wizard.set_providers(&common::both()[1..]);
    save(&mut wizard, &folder);
    // One that sells nothing has the question to answer.
    wizard.set_providers(&common::both()[..1]);
    wizard.set_sells_alone(false);
    wizard.go(Step::Android);
    let mut harness = harness((wizard, TestDialogs::default()), Theme::Dark);
    harness.set_size([1000.0, 1600.0].into());
    harness.run();
    assert!(!has(&harness, "The app at Google Play"));
    picture(&mut harness, "7-android-apk");
    labelled(&harness, Role::RadioButton, "Publish on Google Play").click();
    harness.run();
    assert!(has(&harness, "2. The app at Google Play") && has(&harness, "$25"));
    picture(&mut harness, "7-android-play");

    // The name is copied from there, and never one longer than Google takes.
    let long = "A name that is much too long for Google Play";
    harness.state_mut().0.set_name(long);
    harness.run();
    let title = "2. The app at Google Play";
    harness.get_all_by_label(title).next().unwrap().click();
    harness.run();
    assert!(has(&harness, "28 of 30"));
    assert_eq!(harness.state().0.project().store_page.title, None);
    picture(&mut harness, "7-android-long-name");
    button(&harness, "Copy App name").click();
    harness.step();
    let copied = harness.output().platform_output.commands.clone();
    let wanted = egui::OutputCommand::CopyText("A name that is much too long".to_owned());
    assert!(copied.contains(&wanted), "{copied:?}");

    // Selling there, with its two stages of keys and its products.
    let (wizard, dialogs) = harness.state_mut();
    wizard.set_sells_alone(true);
    wizard.set_providers(&common::both()[1..]);
    wizard.set_console_page(App::Alone, PAGES[0]).unwrap();
    wizard.set_ticked(&Tick::Payments, true);
    wizard.set_ticked(&Tick::LicenceTesters, true);
    dialogs.key_file = Some(common::admin_key_file(&folder));
    harness.run();
    assert!(has(&harness, "so it has to be there"));
    if !has(&harness, "Choose the key file...") {
        let title = "4. Key that uploads your game";
        harness.get_all_by_label(title).next().unwrap().click();
        harness.run();
    }
    // What is done with the key comes once it is here.
    assert!(!has(&harness, "Invite new users") && !has(&harness, "Check with Google Play"));
    picture(&mut harness, "7-android-key");
    button(&harness, "Choose the key file...").click();
    harness.run();
    assert!(!has(&harness, "Create new key"));
    picture(&mut harness, "7-android-key-given");
    assert!(has(&harness, stand_in::ADMIN) && !has(&harness, "PRIVATE"));
    button(&harness, "Open Users and permissions").click();
    harness.run();
    let opened = harness.state().1.pages.last().cloned();
    assert_eq!(
        opened.as_deref(),
        Some("https://play.google.com/console/u/0/developers/123/users-and-permissions")
    );
    button(&harness, "Check with Google Play").click();
    harness.step();
    frames_until_idle(&mut harness);
    assert!(has(&harness, "Checked"));

    // The products, and their prices only after the tick.
    harness
        .state_mut()
        .0
        .set_ticked(&Tick::Released(App::Alone), true);
    harness.run();
    let open = |harness: &mut Harness<'_, State>| {
        let title = "7. Products in Google Play";
        harness.get_all_by_label(title).next().unwrap().click();
        harness.run();
    };
    if !has(&harness, "Send to Google Play") {
        open(&mut harness);
    }
    button(&harness, "Send to Google Play").click();
    harness.step();
    frames_until_idle(&mut harness);
    assert!(google.product(APPS[0], "product_71").is_some());
    if !has(&harness, "Change the prices in Google Play") {
        open(&mut harness);
    }
    harness
        .get_by_label("Change the prices in Google Play")
        .click();
    harness.run();
    google.writes();
    button(&harness, "Set every price anew").click();
    harness.step();
    frames_until_idle(&mut harness);
    assert!(google.writes().is_empty());
    labelled(&harness, Role::CheckBox, "Change what players pay now").click();
    harness.run();
    picture(&mut harness, "7-android-prices");
    button(&harness, "Set every price anew").click();
    harness.step();
    frames_until_idle(&mut harness);
    assert!(!google.writes().is_empty());
}

/// Google Login's stages: what is pasted in the wrong box is named, and no secret is shown.
#[test]
fn google_login_is_set_up_in_one_place() {
    let folder = common::folder("android-login");
    let (mut wizard, _) = game(&folder);
    Kind {
        alone: false,
        sells: false,
        ..Kind::ALL
    }
    .take(&mut wizard);
    wizard.set_app_ids("", APPS[1]);
    let key = folder.join("android-key");
    common::signing_key(&key);
    save(&mut wizard, &folder);
    wizard.go(Step::Android);
    let ours = wizard.signing_key().clone().unwrap().unwrap();
    for (pasted, told) in [
        (ours.sha1.as_str(), "upload key"),
        (ours.sha256.as_str(), "upload key"),
        ("AB:CD", "not a SHA-1"),
    ] {
        let why = wizard.add_play_print(App::Client, pasted).unwrap_err();
        assert!(why.contains(told), "{why}");
        assert_eq!(wizard.notice, Some(Notice::Refused(why)));
    }
    wizard.notice = None;
    assert!(wizard.google_ids_mixed_up().is_none());
    give_logins(&mut wizard);
    let mut logins = wizard.project().logins.clone();
    std::mem::swap(&mut logins.google_secret, &mut logins.google_web_client);
    wizard.set_logins(logins);
    assert!(wizard
        .google_ids_mixed_up()
        .unwrap()
        .contains("client secret"));
    give_logins(&mut wizard);
    assert_eq!(wizard.google_ids_mixed_up(), None);

    // The Game step has no box for what this step has.
    wizard.go(Step::Game);
    let mut harness = harness((wizard, TestDialogs::default()), Theme::Dark);
    harness.set_size([1000.0, 1400.0].into());
    harness.run();
    let fields = |harness: &Harness<'_, State>| {
        let all = harness.query_all_by_role_and_label(Role::TextInput, "Google client id");
        all.count()
    };
    assert_eq!(fields(&harness), 0);
    picture(&mut harness, "7-android-login-in-game");
    harness.state_mut().0.set_android(false, false);
    harness.run();
    assert_eq!(fields(&harness), 1);
}
