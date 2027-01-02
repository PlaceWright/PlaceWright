//! The relay as it is deployed: its files, what it sells, and the secrets its host keeps.

use std::collections::BTreeMap;

use placewright_roles::{hex, Goods};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::item_name;
use crate::asks::{Method, Request};
use crate::hosts::{Host, Job};
use crate::{Fault, Provider, Sales, Settings};

/// The version of the protocol, as `relay.mjs` has it.
const PROTOCOL: u64 = 1;

/// The secret of the host's that holds the key receipts are signed with.
pub const PRIVATE_KEY: &str = "RECEIPT_KEY";

/// The most characters of a relay's name: a host's address has room for no more.
const LONGEST_NAME: usize = 32;

/// A relay ready to be put on a host.
pub struct Package {
    /// Its name on the host, which is a part of its address.
    pub name: String,
    /// What it is made of, its prices among it, in one word: two that differ in anything
    /// but a secret have different versions.
    pub version: String,
    /// The file the host starts.
    pub main: &'static str,
    pub files: Vec<(&'static str, String)>,
    /// The secrets it needs of the host, by name. One with no value is there already, and
    /// stays as it is.
    pub secrets: Vec<(String, Option<String>)>,
}

impl Package {
    /// The relay of a game for a host. `new_key` is the key to sign receipts with, for a
    /// relay that has none yet. `None` for a provider that has no relay.
    pub fn new(
        name: &str,
        host: &dyn Host,
        provider: &dyn Provider,
        settings: &Settings,
        sales: &Sales,
        game: u64,
        new_key: Option<String>,
    ) -> Option<Package> {
        let module = provider.relay()?;
        let mut secrets = vec![(PRIVATE_KEY.to_owned(), new_key)];
        let mut told = BTreeMap::new();
        for field in provider.fields() {
            let given = field.given(settings);
            if field.secret {
                let name = format!("{}_{}", provider.name(), field.key);
                let name = name.to_ascii_uppercase().replace('-', "_");
                secrets.push((name, given.map(str::to_owned)));
            } else if let Some(given) = given {
                told.insert(field.key, given);
            }
        }
        let products = sales.products.iter().map(|item| (Goods::Product, item));
        let passes = sales.passes.iter().map(|item| (Goods::Pass, item));
        let monthly = sales.subscriptions.iter();
        let monthly = monthly.map(|item| (Goods::Subscription, item));
        let sold = products
            .chain(passes)
            .chain(monthly)
            .filter_map(|(goods, item)| {
                let price = item.price(sales)?;
                let one = json!({ "name": item.name, "amount": price.amount() });
                Some((item_name(goods, item.id), one))
            });
        let mut list = json!({
            "game": game.to_string(),
            "provider": provider.name(),
            "currency": sales.currency,
            "settings": told,
            "items": sold.collect::<BTreeMap<_, _>>(),
        });
        // The same whatever line endings the checkout this was built from had.
        let plain = |text: &str| text.replace('\r', "");
        let (main, code) = host.main();
        let mut files = vec![
            (main, plain(code)),
            ("provider.mjs", plain(module)),
            ("relay.mjs", plain(include_str!("../../relay/relay.mjs"))),
        ];
        let mut hash = Sha256::new();
        for text in files
            .iter()
            .map(|(_, text)| text)
            .chain([&list.to_string()])
        {
            hash.update((text.len() as u64).to_le_bytes());
            hash.update(text);
        }
        let version = hex::encode(&hash.finalize()[..8]);
        list["version"] = json!(version);
        files.push(("list.mjs", format!("export default {list};\n")));
        Some(Package {
            name: name.to_owned(),
            version,
            main,
            files,
            secrets,
        })
    }
}

/// A new name for a game's relay: the game's own, as a host takes it, and a few letters
/// that no other has.
pub fn relay_name(game: &str) -> String {
    let mut name = String::new();
    for letter in game.chars().map(|letter| letter.to_ascii_lowercase()) {
        if letter.is_ascii_alphanumeric() {
            name.push(letter);
        } else if !name.is_empty() && !name.ends_with('-') {
            name.push('-');
        }
    }
    let mut end = [0; 3];
    // The system's own source, which does not fail on a machine that runs.
    let _ = getrandom::fill(&mut end);
    name.truncate(LONGEST_NAME - 2 * end.len() - 1);
    let name = match name.trim_end_matches('-') {
        "" => "game",
        name => name,
    };
    format!("{name}-{}", hex::encode(&end))
}

/// Asks a relay just deployed what it is, until it answers as the version and with the key
/// it should: its address may take a while to work.
pub fn try_out(address: &str, version: &str, key: &str, job: &Job<'_>) -> Result<(), Fault> {
    const TRIES: u32 = 40;
    let mut last = String::new();
    for tried in 0..TRIES {
        if tried > 0 {
            job.pause()?;
        }
        let asked = job.asks.ask(&Request {
            method: Method::Get,
            address: format!("{address}/"),
            headers: Vec::new(),
            body: String::new(),
        });
        let reply = match asked {
            Ok(reply) => reply,
            Err(why) => {
                last = why;
                continue;
            }
        };
        let said: Value = serde_json::from_str(&reply.body).unwrap_or_default();
        if said["relay"].as_u64() != Some(PROTOCOL) {
            last = match said["error"].as_str() {
                Some(why) => format!("it answered {}: {why}", reply.status),
                None => format!("it answered {}", reply.status),
            };
            continue;
        }
        if said["version"].as_str() != Some(version) {
            "the one from before still answers".clone_into(&mut last);
            continue;
        }
        if said["key"].as_str() != Some(key) {
            return Err(Fault::new(
                "Relay has another key",
                "The relay is up, but signs with another key than this project's games know. \
                 Make a new key for it.",
            ));
        }
        if said["ready"].as_bool() != Some(true) {
            let why = said["why"].as_str().unwrap_or("it does not say why");
            return Err(Fault::new(
                "Relay cannot take payments",
                format!("The relay is up, but cannot take payments: {why}."),
            ));
        }
        return Ok(());
    }
    Err(Fault::new(
        "Relay does not answer",
        format!(
            "The relay was sent to its host, but does not answer at `{address}`: {last}. Wait a \
             minute and deploy again."
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hosts::hosts;
    use crate::{provider, Item};

    fn sales() -> Sales {
        let item = |id, robux| Item {
            id,
            name: "100 \"coins\"".to_owned(),
            robux,
            ..Item::default()
        };
        Sales {
            products: vec![item(71, Some(300)), item(72, None)],
            passes: vec![item(81, Some(499))],
            subscriptions: vec![item(7, Some(999)), item(8, None)],
            ..Sales::default()
        }
    }

    fn package(settings: &Settings, sales: &Sales) -> Package {
        let paypal = provider("paypal").unwrap();
        let key = Some("the-whole-key".to_owned());
        Package::new("game-1", hosts()[0], paypal, settings, sales, 9, key).unwrap()
    }

    #[test]
    fn it_holds_what_is_sold_in_real_money_and_its_secrets_apart() {
        let settings = crate::stand_in::settings();
        let one = package(&settings, &sales());
        let list = &one
            .files
            .iter()
            .find(|(name, _)| *name == "list.mjs")
            .unwrap()
            .1;
        let list = list.strip_prefix("export default ").unwrap();
        let list: Value = serde_json::from_str(list.trim_end().trim_end_matches(';')).unwrap();
        assert_eq!(list["game"], "9");
        assert_eq!(list["version"], one.version.as_str());
        assert_eq!(list["settings"]["mode"], "sandbox");
        let items = json!({
            "product/71": { "name": "100 \"coins\"", "amount": "3.00" },
            "pass/81": { "name": "100 \"coins\"", "amount": "4.99" },
            "subscription/7": { "name": "100 \"coins\"", "amount": "9.99" },
        });
        assert_eq!(list["items"], items, "what has no price is not on it");
        for (name, text) in &one.files {
            assert!(!text.contains("our-secret") && !text.contains("the-whole-key"));
            // Every file one of them asks for is there.
            for (_, from) in text
                .lines()
                .filter_map(|line| line.split_once(" from \"./"))
            {
                let from = from.trim_end_matches("\";");
                assert!(
                    one.files.iter().any(|(name, _)| *name == from),
                    "{name}: {from}"
                );
            }
        }
        assert_eq!(one.secrets[1].0, "PAYPAL_SECRET");
        assert_eq!(one.secrets[1].1.as_deref(), Some("our-secret"));
    }

    #[test]
    fn its_version_changes_with_what_it_does_and_not_with_a_secret() {
        let settings = crate::stand_in::settings();
        let version = package(&settings, &sales()).version;
        assert_eq!(package(&settings, &sales()).version, version);
        let mut other = settings.clone();
        other.insert("secret".to_owned(), "another".to_owned());
        assert_eq!(package(&other, &sales()).version, version);
        other.insert("mode".to_owned(), "live".to_owned());
        assert_ne!(package(&other, &sales()).version, version);
        let mut dearer = sales();
        dearer.robux = 0.02;
        assert_ne!(package(&settings, &dearer).version, version);
        let paypal = provider("paypal").unwrap();
        let elsewhere = hosts()[1];
        let there = Package::new("game-1", elsewhere, paypal, &settings, &sales(), 9, None);
        assert_ne!(there.unwrap().version, version);
    }

    #[test]
    fn a_relay_has_a_name_every_host_takes() {
        for (game, start) in [
            ("My Game!", "my-game-"),
            ("--", "game-"),
            ("Ünïcode 3", "n-code-3-"),
            (
                "a very very very long name of a game",
                "a-very-very-very-long-nam",
            ),
        ] {
            let name = relay_name(game);
            assert!(name.starts_with(start), "{name}");
            assert!((3..=LONGEST_NAME).contains(&name.len()), "{name}");
            assert!(!name.contains("--") && !name.starts_with('-'), "{name}");
        }
        assert_ne!(relay_name("a"), relay_name("a"));
    }
}
