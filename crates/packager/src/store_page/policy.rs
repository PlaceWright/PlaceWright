//! The privacy policy of a game: a web page that says what the game does with what it knows of
//! its players. Each sentence of it is here because the engine does what it says, or because
//! the project has what it says. It is a template for the developer to check.
//!
//! What the engine keeps, for how long, is in the design docs: `identity.md`, `data-store.md`,
//! `purchases.md`, `chat.md`, `run-log.md`, `admin-panel.md` and `account-deletion.md`. When one of them changes, so
//! does this.

use std::path::{Path, PathBuf};

use placewright_roles::hex;
use sha2::{Digest, Sha256};

use super::{Seller, Uses};

/// The folder of the policy, in the folder of what a store is given: a web host takes it as it
/// is.
pub const FOLDER: &str = "privacy-policy";
pub const FILE: &str = "index.html";

/// Where on the page it is said how an account is deleted.
pub const DELETION: &str = "#delete";

/// Where the policy of a project is.
pub fn path(store_folder: &Path) -> PathBuf {
    store_folder.join(FOLDER).join(FILE)
}

/// How a policy's file stands to the project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    None,
    /// As it would be made now.
    Current,
    /// Made by us, of a project that was changed since.
    Old,
    /// Changed by the developer, or not ours.
    Own,
}

const MARK: &str = "<!-- Made by PlaceWright. Sum: ";
const MARK_END: &str = " -->\n";
const DATE: &str = "<p class=\"date\">";

/// How the file stands to what `uses` would give.
pub fn stands(store_folder: &Path, uses: &Uses) -> Stands {
    let Ok(text) = std::fs::read_to_string(path(store_folder)) else {
        return Stands::None;
    };
    let text = text.replace("\r\n", "\n");
    let Some((page, sum)) = text.rsplit_once(MARK) else {
        return Stands::Own;
    };
    if sum.trim_end() != format!("{}{}", sum_of(page), MARK_END.trim_end()) {
        return Stands::Own;
    }
    match undated(page) == undated(&html(uses, 0)) {
        true => Stands::Current,
        false => Stands::Old,
    }
}

/// Writes the policy for a project, as of a day counted from 1970. One the developer changed is
/// replaced too: ask [`stands`] before.
pub fn write(store_folder: &Path, uses: &Uses, day: i64) -> Result<PathBuf, String> {
    let page = html(uses, day);
    let path = path(store_folder);
    placewright_assets::disk::make_folder(&store_folder.join(FOLDER))?;
    let text = format!("{page}{MARK}{}{MARK_END}", sum_of(&page));
    placewright_assets::disk::write(path.clone(), text.as_bytes())?;
    Ok(path)
}

/// Today, as [`write`] takes it.
pub fn today() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.map_or(0, |since| (since.as_secs() / 86_400) as i64)
}

fn sum_of(page: &str) -> String {
    hex::encode(&Sha256::digest(page))
}

/// The page without its date.
fn undated(page: &str) -> String {
    let lines = page.lines().filter(|line| !line.starts_with(DATE));
    lines.collect::<Vec<_>>().join("\n")
}

/// A day since 1970 as `1 January 2027`.
fn date(day: i64) -> String {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    // Counted from March of the year 0, so that a leap day is a year's last.
    let days = day + 719_468;
    let (era, day) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = (month + 2) % 12;
    let year = year + era * 400 + i64::from(month < 2);
    format!("{day} {} {year}", MONTHS[month as usize])
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The page as it is built.
struct Page(String);

impl Page {
    fn head(&mut self, title: &str) {
        self.0 += &format!("<h2>{title}</h2>\n");
    }

    fn text(&mut self, text: &str) {
        self.0 += &format!("<p>{text}</p>\n");
    }

    fn list(&mut self, items: &[String]) {
        self.0 += "<ul>\n";
        for item in items {
            self.0 += &format!("<li>{item}</li>\n");
        }
        self.0 += "</ul>\n";
    }
}

const STYLE: &str = "\
:root { color-scheme: light dark; }
body { font: 17px/1.6 system-ui, sans-serif; max-width: 42rem; margin: 0 auto; padding: 2rem 1.25rem 4rem; }
h1 { font-size: 1.9rem; line-height: 1.25; }
h2 { font-size: 1.25rem; margin-top: 2.2rem; }
.date { opacity: .7; }
";

/// The policy as a web page.
pub fn html(uses: &Uses, day: i64) -> String {
    let game = escaped(&uses.game);
    let by = uses.developer.as_deref().filter(|name| !name.is_empty());
    let by = escaped(by.unwrap_or("[your name]"));
    let mail = escaped(uses.contact.as_deref().unwrap_or("[your email address]"));
    let link = format!("<a href=\"mailto:{mail}\">{mail}</a>");
    let mut page = Page(format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>Privacy policy of {game}</title>\n<style>\n{STYLE}</style>\n</head>\n<body>\n\
         <h1>Privacy policy of {game}</h1>\n{DATE}Last changed on {}</p>\n",
        date(day)
    ));
    page.text(&format!(
        "{game} is a game made by {by}, called \"we\" here. This page says what the game does \
         with information about you, who else gets it, how long it is kept, and how you have it \
         deleted. If you have a question, write to {link}."
    ));
    if uses.alone {
        alone(&mut page, uses);
    }
    if uses.online {
        online(&mut page, uses);
    }
    if !uses.paid_alone.is_empty() || !uses.paid_online.is_empty() {
        payments(&mut page, uses);
    }
    if uses.app_alone || uses.app_online {
        page.head("On Android");
        page.text(
            "The Android app holds Google Play's own software for payments, which may tell Google \
             how it works. What Google does with what it learns is in \
             <a href=\"https://policies.google.com/privacy\">Google's privacy policy</a>.",
        );
    }
    if uses.asks {
        asks(&mut page, uses);
    }
    never(&mut page, uses);
    if uses.online {
        kept(&mut page, uses);
    }
    deletion(&mut page, uses, &link);
    page.head("Children");
    page.text(&format!(
        "The game does not ask how old you are. If you are a parent and think that your child \
         gave us information that we should not have, write to {link} and we delete it."
    ));
    page.head("Your rights");
    page.text(&format!(
        "You can ask us what we know about you, and have it corrected or deleted. The law where \
         you live may give you more rights than that, and the right to complain to an authority. \
         Write to {link}."
    ));
    page.head("Changes to this page");
    page.text(
        "If the game does something else with information about you, we change this page, and \
         the date at its top.",
    );
    page.0 += "</body>\n</html>\n";
    page.0
}

fn alone(page: &mut Page, uses: &Uses) {
    page.head(match uses.online {
        true => "When you play alone",
        false => "What the game keeps on your device",
    });
    let but = match uses.asks {
        true => "Apart from what is said below of other services, the game does not send it to us",
        false => "The game does not send it to us",
    };
    page.text(&format!(
        "What the game remembers stays on your device: your progress, your settings, how your \
         character looks, and a log of how the game ran, which helps to find faults. {but}. It is \
         there until you delete the game's data."
    ));
    if uses.logins.email {
        page.text(
            "If you make an account with an email address and a password in the game played \
             alone, they are kept on your device too, the password in a scrambled form that it \
             cannot be read from.",
        );
    }
    if let Some(providers) = providers(uses) {
        page.text(&format!(
            "If you log in with {providers}, a page of theirs opens in your browser. They then \
             tell the game your account's number and the name it shows, which the game keeps on \
             your device."
        ));
    }
}

fn providers(uses: &Uses) -> Option<String> {
    let all = [(uses.logins.steam, "Steam"), (uses.logins.google, "Google")];
    let all = all.into_iter().filter(|(on, _)| *on);
    let all: Vec<_> = all.map(|(_, name)| name.to_owned()).collect();
    (!all.is_empty()).then(|| all.join(" or "))
}

fn online(page: &mut Page, uses: &Uses) {
    page.head("When you play online");
    page.text(
        "You then play on servers that we run. They keep this about you, so that you are the \
         same player the next time and keep what you have in the game:",
    );
    let mut kept = vec![
        "A player number, and the name that you are shown by in the game.".to_owned(),
        "When you first came, when you were last there, and how long you played.".to_owned(),
        "The internet address (IP address) that you last joined from. With it we find faults and \
         keep out those who break the rules."
            .to_owned(),
    ];
    if uses.logins.guest {
        kept.push(
            "If you play as a guest: the public half of a key that the game makes on your \
             device. It says nothing about you, and is how the game knows you again."
                .to_owned(),
        );
    }
    if uses.logins.email {
        kept.push(
            "If you register with an email address: the address, and your password in a \
             scrambled form that it cannot be read from."
                .to_owned(),
        );
    }
    if uses.logins.steam {
        kept.push(
            "If you log in with Steam: the number of your Steam account and the name it shows \
             to everybody. We never see your Steam password."
                .to_owned(),
        );
    }
    if uses.logins.google {
        kept.push(
            "If you log in with Google: the number by which Google names your account to this \
             game, and your name there. We do not ask Google for your email address, and never \
             see your password."
                .to_owned(),
        );
    }
    if uses.saves {
        kept.push("What you do in the game that it saves, such as your progress.".to_owned());
    }
    if !uses.paid_online.is_empty() {
        kept.push("What you bought in the game: see below.".to_owned());
    }
    kept.push("Whether you were banned, why, and until when.".to_owned());
    page.list(&kept);
    if uses.admin_panel {
        page.text(
            "The servers also write a log of what happened on them, such as who joined and \
             when, and a record of what our staff did, such as whom they banned.",
        );
    }
    let sees = match uses.chat {
        true => {
            "your name, your character, what you do in the game, and what you write in the chat"
        }
        false => "your name, your character, and what you do in the game",
    };
    page.text(&format!("Other players in the game see {sees}."));
    if uses.chat {
        page.text(
            "What you write in the chat goes through our server, which may hide words in it, to \
             the players it is meant for. The game's own chat is not stored. Do not write \
             anything in it that strangers should not know.",
        );
    }
    match uses.plain {
        false => {
            page.text("What the game and our servers send each other is encrypted on its way.")
        }
        true => {
            page.text("What the game sends to our servers as you join is not encrypted on its way.")
        }
    }
}

fn payments(page: &mut Page, uses: &Uses) {
    page.head("When you buy something");
    let both = uses.paid_alone.iter().chain(&uses.paid_online);
    let mut told: Vec<Seller> = Vec::new();
    for seller in both {
        if !told.contains(seller) {
            told.push(*seller);
        }
    }
    for seller in &told {
        page.text(&match seller.is_google() {
            true => "On an Android device you pay through Google Play. Google takes the payment \
                 and tells the game what you bought. With the purchase the game gives Google the \
                 number of your order and a scrambled form of your player number, so that the \
                 purchase is given to you and to nobody else."
                .to_owned(),
            false => {
                let title = escaped(seller.title);
                let policy = match seller.name {
                    "paypal" => format!(
                        " What {title} does with what it learns is in <a \
                         href=\"https://www.paypal.com/legalhub/privacy-full\">{title}'s privacy \
                         policy</a>."
                    ),
                    _ => String::new(),
                };
                format!(
                    "You pay through {title}, on its own page. We tell {title} what you buy and \
                     what it costs, with a number for the order, and {title} tells us whether you \
                     paid. We never see your card or your password there.{policy}"
                )
            }
        });
    }
    if uses.paid_monthly {
        let named = |all: Vec<&Seller>| {
            let titles: Vec<_> = all.iter().map(|one| escaped(one.title)).collect();
            titles.join(" or ")
        };
        let title = named(uses.paid_online.iter().collect());
        // Google is given none, but for the scrambled form above.
        let told = named(
            uses.paid_online
                .iter()
                .filter(|one| !one.is_google())
                .collect(),
        );
        let number = match told.is_empty() {
            true => String::new(),
            false => format!(" We give {told} your player number with the order."),
        };
        page.text(&format!(
            "If you subscribe to something, {title} takes the price each month until you \
             cancel.{number} We ask {title} now and then whether the subscription goes on, and \
             keep that and your payments with what you bought. You cancel it in the game or with \
             {title}."
        ));
    }
    for one in &uses.monthly_alone {
        let title = escaped(one.title);
        page.text(&format!(
            "If you subscribe to something while you play alone, {title} takes the price each \
             month until you cancel. We give {title} the player number you have on your device \
             with the order. The game asks {title} now and then, through a small program of ours \
             on the web, whether the subscription goes on. That program keeps nothing. Your \
             device keeps the only record here, so if you lose the game's saved data, cancel the \
             subscription with {title}: it goes on charging you until you do."
        ));
    }
    let online =
        "Our servers keep a record of what you bought, what you paid, when, through whom, \
                  and the payment's number there.";
    let alone = "When you play alone, the record of what you bought is on your device.";
    page.text(
        &match (uses.paid_online.is_empty(), uses.paid_alone.is_empty()) {
            (false, false) => format!("{online} {alone}"),
            (false, true) => online.to_owned(),
            _ => alone.to_owned(),
        },
    );
}

fn asks(page: &mut Page, uses: &Uses) {
    page.head("Other services the game uses");
    let sends = uses.sends.as_deref().filter(|text| !text.is_empty());
    page.text(&match sends {
        Some(sends) => escaped(sends).replace('\n', "<br>\n"),
        None => "[Say here what the game sends to other services, to which, and why.]".to_owned(),
    });
}

/// What no game does here, as the engine has no way to it.
fn never(page: &mut Page, uses: &Uses) {
    page.head("What the game does not do");
    let mut never = vec![
        "It does not ask for your location, your contacts, your photos, your camera or your \
         microphone."
            .to_owned(),
    ];
    // What the scripts send elsewhere may be for either.
    if !uses.asks {
        never.push("It has no advertising, and does not follow you in other apps.".to_owned());
        never.push("We do not sell or rent what we know about you.".to_owned());
    }
    page.list(&never);
}

fn kept(page: &mut Page, uses: &Uses) {
    page.head("How long it is kept");
    let mut kept = vec![
        "Your player number, name, logins and last address, until you delete your account."
            .to_owned(),
    ];
    if uses.saves {
        kept.push(
            "What the game saved, until you delete your account. Older versions of it are deleted \
             after 30 days."
                .to_owned(),
        );
    }
    if !uses.paid_online.is_empty() {
        kept.push("The list of sales, for 2 years.".to_owned());
    }
    if uses.admin_panel {
        kept.push(
            "The servers' logs, for 14 days, and the record of what our staff did, for 90 days."
                .to_owned(),
        );
    }
    page.list(&kept);
}

fn deletion(page: &mut Page, uses: &Uses, link: &str) {
    let game = escaped(&uses.game);
    page.0 += "<h2 id=\"delete\">Deleting your account and your data</h2>\n";
    if uses.online {
        delete_online(page, uses, &game, link);
    }
    if uses.alone {
        let what = match uses.online {
            true => "What the game keeps on your device when you play alone is not with us",
            false => "What the game keeps is on your device and not with us",
        };
        let how = match uses.app_alone {
            true => {
                "On Android, open Settings, Apps, the game, Storage, and choose Clear data, or \
                 uninstall the game."
            }
            false => "Delete the folder of the game's saved data.",
        };
        // Without a login there is one player on the device, and no account.
        let account = match uses.has_accounts() && uses.menu {
            true => {
                " To delete one account on it alone, open the game's menu and choose Delete \
                 account."
            }
            false => "",
        };
        page.text(&format!(
            "{what}, so you delete it yourself. {how}{account}"
        ));
        for one in &uses.monthly_alone {
            page.text(&format!(
                "Cancel your subscriptions in the game first. Once its data is deleted, only {} \
                 can cancel them.",
                escaped(one.title)
            ));
        }
    }
}

/// How a player of a hosted game deletes their account, and what is then still kept.
fn delete_online(page: &mut Page, uses: &Uses, game: &str, link: &str) {
    let mut ways = Vec::new();
    if uses.menu {
        ways.push(format!(
            "In {game}: open the game's menu, and choose Delete account beside your name."
        ));
    }
    if let Some(address) = uses.deletion_page().filter(|_| uses.has_accounts()) {
        let address = escaped(&address);
        let guest = match uses.logins.guest {
            true => " A guest has no login to give there.",
            false => "",
        };
        ways.push(format!(
            "Without the game: log in at <a href=\"{address}\">{address}</a>.{guest}"
        ));
    }
    let saved = match uses.saves {
        true => ", and what the game saved for you in the minutes after",
        false => "",
    };
    if ways.is_empty() {
        page.text(&format!(
            "To have your account in {game} deleted, with what we keep about you, write to {link}."
        ));
    } else {
        page.text(&format!(
            "You can delete your account in {game} yourself, with what we keep about you:"
        ));
        page.list(&ways);
        page.text(&format!(
            "Your name, your logins and what you own in the game are deleted at once{saved}. It \
             cannot be undone, and gives no money back."
        ));
        if uses.paid_monthly {
            page.text(
                "A subscription you have is cancelled. We keep its record until that is done.",
            );
        }
        page.text(&format!("If neither works for you, write to {link}."));
    }
    page.text(
        "When you write, say which game it is, and the name that you are shown by in it. We may \
         ask you something by which we know that the account is yours. We then delete it within \
         30 days, and tell you when it is done.",
    );
    page.text("This is kept after your account is deleted:");
    let mut kept = vec![
        "Your player number, for 35 days and with nothing else about you, so that we can look \
         again for what is to be erased."
            .to_owned(),
    ];
    if !uses.paid_online.is_empty() {
        kept.push(
            "If you bought something: the record of the sale, for 2 years from it, with your \
             player number and without your name. We need it to give money back and for our \
             accounts."
                .to_owned(),
        );
    }
    kept.push(
        "If you are banned: that you are, with a scrambled form of how you logged in, until the \
         ban ends, and the internet address that is banned with you, for at most 30 days. \
         Otherwise a ban would end by deleting the account."
            .to_owned(),
    );
    if uses.admin_panel {
        kept.push(
            "The servers' logs, for 14 days, and the record of what our staff did, for 90 days \
             and without your name."
                .to_owned(),
        );
    }
    page.list(&kept);
}

#[cfg(test)]
#[path = "policy_tests.rs"]
mod tests;
