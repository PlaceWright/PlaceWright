//! Whether a game sells anything, as its scripts say, and how its project says players
//! pay. Every id is made up.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::common;

use common::tree::{item, place_text, script};
use placewright_pack::Side;
use placewright_packager::project::{self, Project, Standing};
use placewright_packager::purchases::{self, Evidence};
use placewright_packager::{inspect, outputs};
use placewright_payments::fake_store::FakeStore;
use placewright_payments::google_play::stand_in;
use placewright_payments::hosts::stand_in::Servers;
use placewright_payments::hosts::{self, Job};
use placewright_payments::{Provider, Till, Use};
use placewright_roles::Platform;
use placewright_testkit::keys::RsaKey;

fn found(test: &str, source: &str) -> Evidence {
    let source = format!("local Market = game:GetService(\"MarketplaceService\")\n{source}");
    let main = script("Script", "Main", &source);
    let services = [item(
        "ServerScriptService",
        "ServerScriptService",
        vec![main],
    )];
    let path = common::folder("purchases", test).join("Shop.rbxlx");
    std::fs::write(&path, place_text(&services)).unwrap();
    inspect(&path).unwrap().1.purchases
}

/// What a script says, as `uses | products | passes | untold`.
fn said(source: &str) -> String {
    let found = found("said", source);
    let names = |uses: &[String]| {
        let names = uses.iter().map(|used| used.rsplit(": ").next().unwrap());
        names.collect::<Vec<_>>().join(" ")
    };
    format!(
        "{} | {:?} | {:?} | {}",
        names(&found.uses),
        found.products.keys().collect::<BTreeSet<_>>(),
        found.passes.keys().collect::<BTreeSet<_>>(),
        names(&found.untold)
    )
}

#[test]
fn a_game_that_sells_is_told_from_one_that_does_not() {
    for (source, expected) in [
        ("print(Market:GetProductInfo(5).Name)", " | {} | {} | "),
        (
            "print(Market:GetProductInfo(5, Enum.InfoType.Asset).Name)",
            " | {} | {} | ",
        ),
        ("shop:PromptPurchase(player, 5)", " | {} | {} | "),
        ("print('PromptProductPurchase')", " | {} | {} | "),
        (
            "Market:PromptProductPurchase(player, 71)",
            "PromptProductPurchase | {71} | {} | ",
        ),
        (
            "Market:PromptGamePassPurchase(player, 81)",
            "PromptGamePassPurchase | {} | {81} | ",
        ),
        (
            "Market:PromptPurchase(player, 5)",
            "PromptPurchase | {} | {} | ",
        ),
        (
            "local owned = Market:UserOwnsGamePassAsync(player.UserId, 81)",
            "UserOwnsGamePassAsync | {} | {81} | ",
        ),
        (
            "pcall(Market.UserOwnsGamePassAsync, Market, 1, 81)",
            "UserOwnsGamePassAsync | {} | {81} | ",
        ),
        (
            "Market.UserOwnsGamePassAsync(Market, 1, 81)",
            "UserOwnsGamePassAsync | {} | {81} | ",
        ),
        (
            "print(Market:GetProductInfo(71, Enum.InfoType.Product).Name)",
            "GetProductInfo | {71} | {} | ",
        ),
        (
            "print(Market:GetProductInfoAsync(81, Enum.InfoType.GamePass).Name)",
            "GetProductInfoAsync | {} | {81} | ",
        ),
        (
            "Market.ProcessReceipt = function(receipt) end",
            "ProcessReceipt | {} | {} | ",
        ),
        (
            "function Market.ProcessReceipt(receipt) end",
            "ProcessReceipt | {} | {} | ",
        ),
        (
            "Market.PromptGamePassPurchaseFinished:Connect(print)",
            "PromptGamePassPurchaseFinished | {} | {} | ",
        ),
        (
            "local ids = { Coins = 71, Gems = 72 }\n\
             local function buy(id) Market:PromptProductPurchase(player, id) end\n\
             buy(ids.Coins) buy(ids.Gems)",
            "PromptProductPurchase | {71, 72} | {} | ",
        ),
        (
            // What `ProcessReceipt` gives for, by table and by comparison.
            "local gives = {}\ngives[71] = function() end\n\
             Market.ProcessReceipt = function(receipt)\n\
             if receipt.ProductId == 72 then return end\n\
             local id = receipt.ProductId\nreturn gives[id]() end",
            "ProcessReceipt | {71, 72} | {} | ",
        ),
        (
            // Sent to the server by a client, so found by its name alone.
            "local Shop = { Products = { Coins = 1234567, Icon = 7654321 },\n\
             Passes = { { Id = 2345678, Price = 9999999 } }, Best = 8888888 }\n\
             event.OnServerEvent:Connect(function(player, id)\n\
             Market:PromptProductPurchase(player, id) end)",
            "PromptProductPurchase | {1234567} | {2345678} | PromptProductPurchase",
        ),
        (
            "local pad = workspace.Pad\n\
             Market:PromptGamePassPurchase(player, pad:GetAttribute('Sells'))",
            "PromptGamePassPurchase | {} | {} | PromptGamePassPurchase",
        ),
        (
            "Market:PromptProductPurchase(player, tonumber(io.read()))",
            "PromptProductPurchase | {} | {} | PromptProductPurchase",
        ),
    ] {
        assert_eq!(said(source), expected, "{source}");
    }
}

const PLACE: &str = "[game]\nname = \"Shop\"\n\n[[places]]\nfile = \"Shop.rbxlx\"\n";

fn parse(more: &str) -> Result<Project, String> {
    let path = std::path::Path::new("placewright.toml");
    project::parse(path, &format!("{PLACE}{more}")).map_err(|error| error.to_string())
}

pub(crate) const FULL: &str = r#"
[purchases]
provider = "paypal"
currency = "EUR"   # where we are
robux = 0.0125
experience = 4321
skipped-products = [73] # an old one

[purchases.paypal]
mode = "sandbox"
client-id = "our-app"

[[purchases.products]]
# what most players buy
id = 71
name = "100 coins"
robux = 300
icon = 555
fetched = true

[[purchases.passes]]
id = 81
name = "Gold"
description = "It shines."
"#;

/// The fields a game played so still needs.
fn keys(purchases: &project::Purchases, uses: &[Use]) -> Vec<&'static str> {
    let missing = purchases.through()[0].missing_fields(uses);
    missing.iter().map(|field| field.key).collect()
}

#[test]
fn how_players_pay_is_read_and_written_back() {
    let usual = parse("").unwrap();
    assert_eq!(usual.purchases, project::Purchases::default());
    assert_eq!(usual.purchases.sales.currency, "USD");
    assert_eq!(usual.purchases.sales.robux, 0.01);
    assert_eq!(usual.purchases.through()[0].provider().name(), "paypal");
    assert_eq!(
        keys(&usual.purchases, &[Use::Hosted]),
        ["client-id", "secret"]
    );
    assert_eq!(
        keys(&usual.purchases, &[Use::Alone]),
        ["client-id", "secret"],
        "its relay needs them"
    );
    assert!(!usual.to_toml().contains("purchases"));
    let mut told = usual.clone();
    told.purchases.take_secrets(secret);
    let token = ("token".to_owned(), "a-token".to_owned());
    told.purchases.relay.told.extend([token]);
    assert!(
        !told.to_toml().contains("purchases"),
        "a secret is not said"
    );

    let mut full = parse(FULL).unwrap();
    assert!(full.notes.is_empty(), "{:?}", full.notes);
    assert_eq!(full.to_toml(), format!("{PLACE}{FULL}"));
    assert_eq!(keys(&full.purchases, &[Use::Hosted]), ["secret"]);
    let sales = &mut full.purchases.sales;
    let price = sales.products[0].price(sales).unwrap();
    assert_eq!(price.to_string(), "€3.75");
    assert_eq!(sales.passes[0].robux, None);

    sales.robux = 0.02;
    sales.passes.clear();
    let mut coins = sales.products[0].clone();
    coins.id = 72;
    sales.products.push(coins);
    let text = full.to_toml();
    assert!(text.contains("# what most players buy") && text.contains("# where we are"));
    assert!(!text.contains("passes"), "{text}");
    let again = project::parse(&full.path, &text).unwrap();
    assert_eq!(again.purchases, full.purchases);

    let mut new = Project::new("placewright.toml".into(), "Shop".to_owned());
    new.places = full.places.clone();
    new.purchases = full.purchases.clone();
    let again = project::parse(&new.path, &new.to_toml()).unwrap();
    assert_eq!(again.purchases, full.purchases);
}

#[test]
fn what_is_wrong_in_it_is_said_with_its_line() {
    for (from, to, line, says) in [
        (
            "\"paypal\"\n",
            "\"pigeon\"\n",
            8,
            "must be one of these: paypal",
        ),
        ("\"EUR\"", "\"GOLD\"", 9, "one PayPal takes, by its code"),
        ("0.0125", "0", 10, "what one Robux is worth"),
        (
            "\"sandbox\"",
            "\"moon\"",
            15,
            "paypal.mode must be live or sandbox",
        ),
        (
            "client-id = \"our-app\"",
            "secret = \"our-secret\"",
            16,
            "PLACEWRIGHT_PAYPAL_SECRET",
        ),
        ("id = 71\n", "", 18, "this has no id"),
        ("robux = 300", "robux = \"300\"", 22, "whole number"),
    ] {
        let why = parse(&FULL.replace(from, to)).unwrap_err();
        assert!(why.contains(says), "{why}");
        assert!(
            why.starts_with(&format!("placewright.toml:{line}:")),
            "{why}"
        );
    }
    let odd = parse(&FULL.replace("[purchases.paypal]\n", "[purchases.paypal]\nphone = 1\n"));
    assert_eq!(odd.unwrap().notes[0].field, "purchases.paypal.phone");
}

/// What a game may choose among in these tests: one that pays by a page, and one that sells
/// by a store of the player's device.
fn known() -> [&'static dyn Provider; 2] {
    [
        placewright_payments::provider("paypal").unwrap(),
        &FakeStore,
    ]
}

fn parse_known(more: &str) -> Result<Project, String> {
    let path = std::path::Path::new("placewright.toml");
    let project = project::parse_among(path, &format!("{PLACE}{more}"), &known());
    project.map_err(|error| error.to_string())
}

fn names(purchases: &project::Purchases) -> Vec<&'static str> {
    let through = purchases.through().iter();
    through.map(|paid| paid.provider().name()).collect()
}

#[test]
fn a_game_may_have_a_provider_for_each_platform() {
    // One written with a provider alone is as it was, and so is one with a list of one.
    let list = FULL.replace("provider = \"paypal\"", "providers = [ \"paypal\" ] # ours");
    for text in [FULL, &list] {
        let project = parse(text).unwrap();
        assert!(project.notes.is_empty(), "{:?}", project.notes);
        assert_eq!(names(&project.purchases), ["paypal"]);
        assert_eq!(project.to_toml(), format!("{PLACE}{text}"));
    }

    let both = FULL.replace(
        "provider = \"paypal\"",
        "providers = [\"fake-store\", \"paypal\"]",
    );
    let mut project = parse_known(&both).unwrap();
    assert!(project.notes.is_empty(), "{:?}", project.notes);
    assert_eq!(project.to_toml(), format!("{PLACE}{both}"));
    let purchases = &mut project.purchases;
    assert_eq!(names(purchases), ["fake-store", "paypal"]);
    let by = |purchases: &project::Purchases, platform| {
        purchases.serving(platform).map(|provider| provider.name())
    };
    assert_eq!(by(purchases, Platform::Android), Some("fake-store"));
    assert_eq!(by(purchases, Platform::Desktop), Some("paypal"));
    assert_eq!(by(purchases, Platform::Browser), Some("paypal"));
    // The relay is of the one that has one.
    let relayed = purchases.relayed().unwrap();
    assert_eq!(relayed.provider().name(), "paypal");
    assert_eq!(relayed.settings["client-id"], "our-app");
    assert!(purchases.relay_package(1, "a", None).is_some());
    // Each secret is asked for by its provider's name.
    purchases.take_secrets(|name| Some(name.to_ascii_lowercase()));
    let told = |purchases: &project::Purchases, at: usize, key: &str| {
        purchases.through()[at].settings.get(key).cloned()
    };
    let of_store = Some("placewright_fake_store_key".to_owned());
    assert_eq!(told(purchases, 0, "key"), of_store);
    let of_paypal = Some("placewright_paypal_secret".to_owned());
    assert_eq!(told(purchases, 1, "secret"), of_paypal);
    let text = project.to_toml();
    assert!(!text.contains("placewright_"), "a secret is not said");

    // From one to both and back: what the one was told stays.
    let mut project = parse_known(FULL).unwrap();
    project.purchases.choose(&known());
    let text = project.to_toml();
    assert!(!text.contains("provider ="), "{text}");
    assert!(
        text.contains("providers = [\"paypal\", \"fake-store\"]"),
        "{text}"
    );
    let text = text.replacen(PLACE, "", 1);
    let mut again = parse_known(&text).unwrap();
    assert_eq!(again.purchases, project.purchases);
    again.purchases.choose(&known()[..1]);
    assert!(again.to_toml().contains("providers = [\"paypal\"]"));
    assert_eq!(
        again.purchases.through()[0].settings["client-id"],
        "our-app"
    );

    for (wrong, says) in [
        ("providers = []", "must be a list of these: paypal"),
        ("providers = \"paypal\"", "must be a list of these"),
        ("providers = [3]", "must be a list of these"),
        ("providers = [\"paypal\", \"paypal\"]", "names paypal twice"),
        (
            "provider = \"paypal\"\nproviders = [\"paypal\"]",
            "both provider and providers",
        ),
    ] {
        let why = parse(&format!("\n[purchases]\n{wrong}\n")).unwrap_err();
        assert!(why.contains(says), "{wrong}: {why}");
        assert!(why.starts_with("placewright.toml:"), "{why}");
    }
    // One that a game cannot choose yet is told from one that there is not.
    for named in [
        "provider = \"google-play\"",
        "providers = [\"paypal\", \"google-play\"]",
    ] {
        assert!(parse(&format!("\n[purchases]\n{named}\n")).is_ok());
        let why = parse_known(&format!("\n[purchases]\n{named}\n")).unwrap_err();
        assert!(why.contains("Google Play, which is not built yet"), "{why}");
    }
}

#[test]
fn a_server_is_given_the_settings_of_every_provider() {
    let folder = common::folder("purchases", "several");
    let outputs_of = "standalone = true\nserver = true\nbrowser = true";
    let mut project = selling(&folder, outputs_of, FULL);
    let report = inspect(&project.place_path(&project.places[0])).unwrap().1;
    let found = purchases::of_project(&[report]);
    let says = |project: &Project, what: &str| {
        let missing = purchases::missing(project, &found);
        missing.iter().filter(|one| one.contains(what)).count()
    };

    // With the store alone there are players who cannot buy, and the report says which.
    let nowhere = "where Fake store does not sell";
    project.purchases.choose(&known()[1..]);
    assert_eq!(says(&project, nowhere), 2);
    assert_eq!(says(&project, "nothing can be bought on a computer"), 1);
    assert_eq!(says(&project, "nothing can be bought in a browser"), 1);
    assert_eq!(says(&project, "relay"), 0, "there is none to deploy");

    let mut project = selling(&folder, outputs_of, FULL);
    project.purchases.choose(&known());
    assert_eq!(says(&project, "does not sell"), 0);
    // No output is for the store's players, so nothing waits for its key.
    assert_eq!(says(&project, "PLACEWRIGHT_FAKE_STORE_KEY"), 0);
    let built = common::bake(&project);
    let is_on = |project: &Project| {
        let config = outputs::server_config(project, &built.server, false);
        config.contains("\npayments = ")
    };
    assert!(!is_on(&project));
    project.purchases.take_secrets(secret);
    assert!(is_on(&project));
    let without = project.outputs;
    project.outputs.client = true;
    project.outputs.client_android = true;
    assert_eq!(says(&project, "PLACEWRIGHT_FAKE_STORE_KEY"), 1);
    assert!(!is_on(&project));

    project.purchases.take_secrets(|name| match name {
        "PLACEWRIGHT_FAKE_STORE_KEY" => Some("a-store-key".to_owned()),
        _ => secret(name),
    });
    assert_eq!(says(&project, "is given, in the wizard"), 0);
    // What is told all it needs goes along, for a client made before.
    project.outputs = without;
    let runtimes = crate::outputs::runtimes(&folder, &crate::outputs::ALL, false);
    let out = folder.join("build");
    outputs::write(&project, &built, &runtimes, &out).unwrap();
    let config = std::fs::read_to_string(out.join("server/server.toml")).unwrap();
    assert!(config.contains("\npayments = "), "{config}");
    let text = std::fs::read_to_string(out.join("server/payments.toml")).unwrap();
    let till = Till::read_among(&text, |_| None, &known()).unwrap();
    assert_eq!(till.titles(), "PayPal and Fake store");
    assert!(text.contains(SECRET) && text.contains("a-store-key"));
}

/// Google Play: what goes where.
#[test]
fn google_plays_settings_go_to_the_server_or_into_the_game_played_alone() {
    let (account, licence) = (RsaKey::make(), RsaKey::make());
    let key_file = stand_in::key_file(&account.pem());
    let table = |more: &str| {
        let providers = "providers = [\"paypal\", \"google-play\"]";
        let text = FULL.replace("provider = \"paypal\"", providers);
        format!("{text}\n[purchases.google-play]\napp-id = \"com.studio.game\"\n{more}")
    };
    let path = Path::new("placewright.toml");
    let read = |more: &str| {
        let project = project::parse(path, &format!("{PLACE}{}", table(more)));
        project.map_err(|error| error.to_string())
    };
    let why = read("service-account = \"{}\"\n").unwrap_err();
    assert!(
        why.contains("PLACEWRIGHT_GOOGLE_PLAY_SERVICE_ACCOUNT"),
        "{why}"
    );
    let why = read("licence-key = \"MIIB\"\n").unwrap_err();
    assert!(why.contains("licence-key must be the key"), "{why}");

    // With no licence key the game played alone does not sell by it.
    let without = read("").unwrap();
    assert!(without.purchases.stores_used().is_empty());
    let key = licence.public();
    let licence_key = format!("licence-key = \"{key}\"\n");
    let mut chosen = read(&licence_key).unwrap();
    chosen.purchases.take_secrets(|name| match name {
        "PLACEWRIGHT_GOOGLE_PLAY_SERVICE_ACCOUNT" => Some(key_file.clone()),
        _ => secret(name),
    });
    let paid = &chosen.purchases.through()[1];
    assert!(paid.missing_fields(&[Use::Hosted, Use::Alone]).is_empty());

    let folder = common::folder("purchases", "google-play");
    let mut project = selling(&folder, "standalone = true\nserver = true", "");
    project.purchases = chosen.purchases;
    assert!(!project.to_toml().contains("service_account"));
    let built = common::bake(&project);
    let stores = &built.game.index.stores;
    let told = [
        ("app-id".to_owned(), "com.studio.game".to_owned()),
        ("licence-key".to_owned(), key),
    ];
    assert_eq!(stores["google-play"], told.into());
    assert_eq!(stores.len(), 1);
    for pack in [&built.game, &built.client, &built.server] {
        let text = pack.index.write();
        assert!(!text.contains("service") && !text.contains("PRIVATE"));
    }
    assert!(built.client.index.stores.is_empty() && built.server.index.stores.is_empty());

    // The server's file holds the key whole, and no licence key.
    let runtimes = crate::outputs::runtimes(&folder, &crate::outputs::ALL, false);
    let out = folder.join("build");
    outputs::write(&project, &built, &runtimes, &out).unwrap();
    let text = std::fs::read_to_string(out.join("server/payments.toml")).unwrap();
    assert!(!text.contains("licence-key"));
    let till = Till::read(&text, |_| None).unwrap();
    assert_eq!(till.titles(), "PayPal and Google Play");
    assert!(text.ends_with(&till.write()));
    let document: toml_edit::DocumentMut = text.parse().unwrap();
    let kept = document["google-play"]["service-account"].as_str();
    assert!(kept == Some(key_file.as_str()), "the key is not whole");

    // What the single-player game needs is asked for where it is made for Android alone.
    let report = inspect(&project.place_path(&project.places[0])).unwrap().1;
    let found = purchases::of_project(&[report]);
    let key = "licence-key".to_owned();
    project.purchases.through_mut()[1].settings.remove(&key);
    let asks = |project: &Project| {
        let missing = purchases::missing(project, &found);
        missing.iter().any(|one| one.contains(&key))
    };
    assert!(!asks(&project));
    project.outputs.client = true;
    project.outputs.client_android = true;
    assert!(!asks(&project));
    project.outputs.standalone_android = true;
    assert!(asks(&project));
    project.purchases.sells_alone = false;
    assert!(!asks(&project));
    assert!(project.purchases.stores_used().is_empty());
}

pub(crate) const SECRET: &str = "a-secret-no-player-may-have";

pub(crate) fn secret(name: &str) -> Option<String> {
    (name == "PLACEWRIGHT_PAYPAL_SECRET").then(|| SECRET.to_owned())
}

/// A project whose one script sells product 71.
pub(crate) fn selling(folder: &Path, outputs: &str, more: &str) -> Project {
    let source = "game:GetService(\"MarketplaceService\"):PromptProductPurchase(who, 71)";
    let main = script("Script", "Main", source);
    let services = [item(
        "ServerScriptService",
        "ServerScriptService",
        vec![main],
    )];
    let more = format!("[outputs]\n{outputs}\n{more}");
    common::project_in(folder, &place_text(&services), "", &more)
}

#[test]
fn what_is_still_needed_goes_by_the_outputs() {
    let folder = common::folder("purchases", "needed");
    let hosted = "standalone = false\nserver = true";
    let both = "standalone = true\nserver = true";
    let alone = "standalone = true";
    let priced = FULL;
    let unpriced = "";
    let id = "until [purchases.paypal] has client-id";
    let word = "until the PayPal secret is given, in the wizard or as PLACEWRIGHT_PAYPAL_SECRET";
    let price = "product 71 has no price";
    let server = "its relay is not deployed";
    for (outputs, more, expected) in [
        (hosted, unpriced, vec![id, word, price]),
        (hosted, priced, vec![word]),
        (both, priced, vec![word, server]),
        (alone, unpriced, vec![server, price]),
        (alone, priced, vec![server]),
    ] {
        let mut project = selling(&folder, outputs, more);
        let report = inspect(&project.place_path(&project.places[0])).unwrap().1;
        let found = purchases::of_project(&[report]);
        let missing = purchases::missing(&project, &found);
        let as_expected = missing.iter().zip(&expected).all(|(a, b)| a.contains(b));
        assert!(
            missing.len() == expected.len() && as_expected,
            "{missing:?}"
        );
        project.purchases.take_secrets(secret);
        let missing = purchases::missing(&project, &found);
        assert!(!missing.iter().any(|one| one.contains(word)), "{missing:?}");

        // With a relay there is nothing left to say of the game played alone, until what
        // it sells changes.
        deploy(&mut project, &Servers::default());
        let missing = purchases::missing(&project, &found);
        assert!(
            !missing.iter().any(|one| one.contains("relay")),
            "{missing:?}"
        );
        project.purchases.sales.robux = 0.5;
        let missing = purchases::missing(&project, &found);
        let old = missing
            .iter()
            .any(|one| one.contains("older items or prices"));
        let expected = outputs.contains("standalone = true") && more == priced;
        assert_eq!(old, expected, "{missing:?}");

        // One that is to sell nothing needs no relay, and is built with none.
        project.purchases.sells_alone = false;
        let missing = purchases::missing(&project, &found);
        assert!(
            !missing.iter().any(|one| one.contains("relay")),
            "{missing:?}"
        );
        assert_eq!(common::bake(&project).game.index.relay, None);
    }
}

#[test]
fn a_game_played_alone_can_be_told_to_sell_nothing() {
    let mut project = parse(FULL).unwrap();
    assert!(project.purchases.sells_alone);
    assert!(!project.to_toml().contains("standalone"));
    project.purchases.sells_alone = false;
    let text = project.to_toml();
    assert!(text.contains("standalone = false"), "{text}");
    let mut again = project::parse(&project.path, &text).unwrap();
    assert!(!again.purchases.sells_alone && again.notes.is_empty());
    assert_eq!(
        again.purchases.sells_in(vec![Use::Hosted, Use::Alone]),
        [Use::Hosted]
    );
    again.purchases.sells_alone = true;
    assert!(again.to_toml().contains("standalone = true"));
    let odd = parse("\n[purchases]\nstandalone = 1\n").unwrap_err();
    assert!(odd.contains("standalone"), "{odd}");
}

/// An icon the game's items have and the project has not is told of as what it is.
#[test]
fn an_icon_that_did_not_come_is_no_missing_asset() {
    let folder = common::folder("purchases", "icon");
    let icon = "\n[[purchases.products]]\nid = 71\nrobux = 5\nicon = 903\n";
    let project = selling(&folder, "standalone = true", icon);
    let built = common::bake(&project);
    let asset = built.assets.iter().find(|one| one.id() == Some(903));
    assert!(asset.unwrap().is_sale_icon());
    let lines = outputs::report(&built, &outputs::Written::default());
    let line = lines.iter().find(|line| line.contains("903")).unwrap();
    assert!(line.starts_with("no icon: "), "{line}");
    assert!(line.contains("still sells"), "{line}");
    assert!(!line.contains("MISSING"), "{line}");
}

/// Deploys the project's relay as the wizard does, to hosts played by a stand-in.
fn deploy(project: &mut Project, servers: &Servers) {
    let purchases = &mut project.purchases;
    let host = purchases.relay.host();
    let token = hosts::stand_in::token(host.name()).to_owned();
    purchases.relay.told.insert("token".to_owned(), token);
    let told = &mut purchases.relay.told;
    host.check(told, servers).unwrap();
    let work = purchases.deployment(&project.name, project.game_id);
    let job = Job {
        asks: servers,
        stop: &AtomicBool::new(false),
        say: &|_, _| {},
        wait: Duration::ZERO,
    };
    let deployed = work.unwrap().run(&job).unwrap();
    purchases.relay.is_at(deployed);
}

#[test]
fn the_relay_is_written_back_without_its_token() {
    for host in hosts::hosts() {
        let mut project = parse(FULL).unwrap();
        project.purchases.take_secrets(secret);
        project.purchases.relay.set_host(*host);
        assert_eq!(project.purchases.relay_stands(0), Standing::None);
        deploy(&mut project, &Servers::default());
        assert_eq!(project.purchases.relay_stands(0), Standing::Current);
        assert_eq!(project.purchases.relay_stands(5), Standing::OutOfDate);
        let token = hosts::stand_in::token(host.name());
        let text = project.to_toml();
        assert!(!text.contains(token), "{text}");
        assert!(!format!("{:?}", project.purchases).contains(token));

        let mut again = project::parse(&project.path, &text).unwrap();
        assert!(again.notes.is_empty(), "{:?}", again.notes);
        assert_eq!(again.purchases.relay.at, project.purchases.relay.at);
        assert_eq!(again.purchases.relay_stands(0), Standing::Current);
        assert_eq!(again.to_toml(), text);
        assert_eq!(again.purchases.relay.host().name(), host.name());
        // Elsewhere there is nothing yet.
        let mut all = hosts::hosts().iter();
        let other = all.find(|one| one.name() != host.name()).unwrap();
        again.purchases.relay.set_host(*other);
        assert_eq!(again.purchases.relay_stands(0), Standing::None);
        assert!(!again.to_toml().contains("address"));

        let own = format!("[purchases.relay.{}]\n", host.name());
        let leaked = format!(
            "{FULL}\n[purchases.relay]\nhost = \"{}\"\n\n{own}token = \"{token}\"\n",
            host.name()
        );
        let why = parse(&leaked).unwrap_err();
        assert!(why.contains("may not be in this file"), "{why}");
    }
    let odd = format!("{FULL}\n[purchases.relay]\naddress = \"http://here\"\nkey = \"x\"\n");
    assert!(parse(&odd).unwrap_err().contains("https://"));
    let odd = format!("{FULL}\n[purchases.relay]\nhost = \"moon\"\n");
    assert!(parse(&odd)
        .unwrap_err()
        .contains("one of these: cloudflare, deno"));
}

/// Every file under a folder.
pub(crate) fn files(folder: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            all.extend(files(&path));
        } else {
            all.push(path);
        }
    }
    all
}

#[test]
fn the_secret_is_in_the_files_of_the_game_servers_alone() {
    for (hosting, holders) in [
        ("run", ["server/payments.toml"]),
        ("agents", ["server/host/payments.toml"]),
    ] {
        let folder = common::folder("purchases", hosting);
        let outputs_of = format!(
            "standalone = true\nserver = true\nclient = true\nbrowser = true\n\
             hosting = \"{hosting}\"\ncoordinator = \"https://play.example.com:50000\""
        );
        let mut project = selling(&folder, &outputs_of, FULL);
        project.purchases.take_secrets(secret);
        assert!(!format!("{project:?}").contains(SECRET));
        let servers = Servers::default();
        deploy(&mut project, &servers);
        let relay = project.purchases.relay.at.clone().unwrap();
        let there = servers.relay(relay.address()).unwrap();
        assert_eq!(there.secrets["PAYPAL_SECRET"], SECRET);
        // The number the private key is, as it is written.
        let private: serde_json::Value =
            serde_json::from_str(&there.secrets["RECEIPT_KEY"]).unwrap();
        let private = private["d"].as_str().unwrap().to_owned();
        let token = hosts::stand_in::token("cloudflare").to_owned();
        std::fs::write(&project.path, project.to_toml()).unwrap();
        let built = common::bake(&project);
        let runtimes = crate::outputs::runtimes(&folder, &crate::outputs::ALL, true);
        let out = folder.join("build");
        let written = outputs::write(&project, &built, &runtimes, &out).unwrap();
        assert!(written.skipped.is_empty(), "{:?}", written.skipped);

        let has = |bytes: &[u8], text: &str| {
            let mut parts = bytes.windows(text.len());
            parts.any(|part| part == text.as_bytes())
        };
        let holds = |bytes: &[u8]| {
            // No file at all has these two.
            assert!(!has(bytes, &private) && !has(bytes, &token));
            has(bytes, SECRET)
        };
        let mut held = Vec::new();
        for path in files(&folder) {
            let bytes = std::fs::read(&path).unwrap();
            let name = path.strip_prefix(&out).unwrap_or(&path);
            let name = name.to_string_lossy().replace('\\', "/");
            if holds(&bytes) {
                held.push(name);
            } else if name.ends_with(".zip") {
                // A zip's names are not squeezed: only the game servers' has the file.
                let file = b"/payments.toml";
                let has = bytes.windows(file.len()).any(|part| part == file);
                let expected = match hosting {
                    "run" => "Game-server.zip",
                    _ => "Game-host.zip",
                };
                assert_eq!(has, name.ends_with(&expected["Game".len()..]), "{name}");
            }
        }
        assert_eq!(held, holders);
        // What the packs hold squeezed.
        for (pack, side) in [
            (&built.game, Side::Client),
            (&built.game, Side::Server),
            (&built.client, Side::Client),
            (built.browser(), Side::Client),
            (&built.server, Side::Server),
        ] {
            assert!(!common::load_all(pack, side).iter().any(|one| holds(one)));
        }

        // The game played alone knows its relay, and no other.
        let known = built.game.index.relay.clone().unwrap();
        assert_eq!(
            (&*known.address, &*known.key),
            (relay.address(), relay.key())
        );
        for pack in [&built.client, built.browser(), &built.server] {
            assert_eq!(pack.index.relay, None);
        }

        let read = |name: &str| std::fs::read_to_string(out.join(name)).unwrap();
        let on = "\npayments = \"payments.toml\"";
        if hosting == "run" {
            assert!(read("server/server.toml").contains(on));
        } else {
            assert!(read("server/host/server.toml").contains(on));
            assert!(!read("server/coordinator/server.toml").contains("payments"));
        }
    }
}

#[test]
fn a_secret_that_was_not_given_is_a_line_to_fill_in() {
    let folder = common::folder("purchases", "no-secret");
    let project = selling(&folder, "standalone = false\nserver = true", FULL);
    let built = common::bake(&project);
    let config = outputs::server_config(&project, &built.server, false);
    assert!(config.contains("\n# payments = "), "{config}");
    let runtimes = crate::outputs::runtimes(&folder, &crate::outputs::ALL, false);
    let out = folder.join("build");
    outputs::write(&project, &built, &runtimes, &out).unwrap();
    let text = std::fs::read_to_string(out.join("server/payments.toml")).unwrap();
    assert!(text.contains("client-id = \"our-app\""), "{text}");
    assert!(text.contains("# secret = \"\""), "{text}");

    let details = common::load(&built.server, Side::Server, placewright_pack::ids::DETAILS);
    let details = String::from_utf8(details).unwrap();
    assert!(details.contains("\"100 coins\"") && details.contains("\"EUR\""));
    assert!(!details.contains("our-app"), "{details}");
}

/// The place in `fixtures/places/18-purchases` writes no id where it is used.
#[test]
fn the_fixture_places_ids_are_found_in_its_tables_and_attributes() {
    let path = placewright_testkit::places::path("18-purchases/Purchases.rbxlx");
    let found = inspect(&path).unwrap().1.purchases;
    let of = |ids: &purchases::Ids| ids.keys().copied().collect::<Vec<_>>();
    assert_eq!(of(&found.products), [3754210372, 3754210613, 3754210925]);
    assert_eq!(of(&found.passes), [2134157908, 2134460523]);
    assert_eq!(of(&found.subscriptions), [2718281828, 3141592653]);
    assert!(found.offers_premium());
}

const MONTHLY: &str = r#"
[purchases]
provider = "paypal"
currency = "USD"
robux = 0.01
skipped-subscriptions = ["EXP-93"]
premium = "EXP-92"

[[purchases.subscriptions]]
id = "EXP-91"
name = "The club"
price = "4.99" # as on Roblox

[[purchases.subscriptions]]
id = "EXP-92"
name = "Patron"
robux = 999
"#;

#[test]
fn subscriptions_are_read_and_written_back() {
    let mut project = parse(MONTHLY).unwrap();
    assert!(project.notes.is_empty(), "{:?}", project.notes);
    assert_eq!(project.to_toml(), format!("{PLACE}{MONTHLY}"));
    let sales = &mut project.purchases.sales;
    let prices = sales.subscriptions.iter();
    let prices = prices.map(|one| one.price(sales).unwrap().to_string());
    assert_eq!(prices.collect::<Vec<_>>(), ["$4.99", "$9.99"]);
    assert_eq!(sales.premium, Some(92));
    assert_eq!(project.purchases.skipped_subscriptions, [93]);

    let sales = &mut project.purchases.sales;
    sales.subscriptions[0].money = None;
    sales.subscriptions[0].robux = Some(500);
    sales.subscriptions[1].robux = None;
    sales.subscriptions[1].money = Some("12.50".to_owned());
    sales.premium = Some(91);
    let again = project::parse(&project.path, &project.to_toml()).unwrap();
    assert_eq!(again.purchases, project.purchases);

    for (from, to, says) in [
        ("id = \"EXP-91\"", "id = 91", "id = \"EXP-11111111\""),
        ("id = \"EXP-91\"", "id = \"91\"", "id = \"EXP-11111111\""),
        ("id = \"EXP-91\"", "id = \"EXP-92\"", "have the id EXP-92"),
        ("\"4.99\"", "\"4.999\"", "what it costs each month in USD"),
        ("\"4.99\"", "\"0\"", "what it costs each month in USD"),
        (
            "robux = 999",
            "robux = 999\nprice = \"1\"",
            "both robux and price",
        ),
        (
            "premium = \"EXP-92\"",
            "premium = \"EXP-94\"",
            "the id of one of",
        ),
    ] {
        let why = parse(&MONTHLY.replace(from, to)).unwrap_err();
        assert!(why.contains(says), "{why}");
    }
}

#[test]
fn the_ids_of_subscriptions_are_found_and_what_they_need_is_said() {
    let source = "local Club = 'EXP-91'\n\
        Market:PromptSubscriptionPurchase(player, Club)\n\
        Market:GetUserSubscriptionStatusAsync(player, 'EXP-92')\n\
        Market:PromptPremiumPurchase(player)";
    let evidence = found("monthly", source);
    let ids: Vec<_> = evidence.subscriptions.keys().copied().collect();
    assert_eq!(ids, [91, 92]);
    assert!(evidence.products.is_empty() && evidence.passes.is_empty());
    assert!(evidence.sells() && evidence.offers_premium());

    let folder = common::folder("purchases", "monthly-needs");
    let said = |outputs: &str, more: &str| {
        let project = selling(&folder, outputs, more);
        purchases::unsubscribed(&project, &evidence).join("\n")
    };
    let hosted = "standalone = false\nserver = true";
    // PayPal renews them for a hosted game, and for one played alone.
    assert_eq!(said(hosted, MONTHLY), "");
    assert_eq!(said("standalone = true\nserver = true", MONTHLY), "");
    // So does Google Play, on a phone.
    let google = MONTHLY.replace("provider = \"paypal\"", "provider = \"google-play\"");
    let phone = format!("{hosted}\nclient-android = true\nclient-app-id = \"com.studio.game\"");
    assert_eq!(said(&phone, &google), "");
    // Played alone there, nothing that is signed says until when one is paid.
    let alone = "standalone = true\nstandalone-android = true\n[android]\nstandalone-app-id = \"com.studio.game\"";
    let alone = said(alone, &google);
    assert!(
        alone.contains("nobody can subscribe in the single-player game on Android"),
        "{alone}"
    );
    assert_eq!(alone.lines().count(), 1, "{alone}");
    let none = said(hosted, &MONTHLY.replace("premium = \"EXP-92\"\n", ""));
    assert!(
        none.contains("one of the game's subscriptions stands for it"),
        "{none}"
    );

    // One whose price Roblox did not give is asked for, though it was fetched.
    let fetched = MONTHLY.replace("price = \"4.99\" # as on Roblox", "fetched = true");
    let missing = purchases::missing(&selling(&folder, hosted, &fetched), &evidence).join("\n");
    assert!(
        missing.contains("the subscription EXP-91 has no price"),
        "{missing}"
    );
    assert!(!missing.contains("EXP-92"), "{missing}");
}
