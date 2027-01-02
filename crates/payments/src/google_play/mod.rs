//! Google Play's own billing, which sells in the app a game is on Android, and nowhere else.
//!
//! The app shows Google's screen and gets a token for the purchase. In a hosted game the
//! server asks Google about the token with the key of a service account of the developer's,
//! and consumes the purchase ([`teller`]), or acknowledges a subscription and has it cancelled
//! ([`subscriptions`]). A game played alone has no server that may hold
//! that key: what it believes is Google's signature on the purchase ([`alone`]), and the app
//! consumes it. [`catalog`] puts what the game sells in Google Play.
//!
//! All of it is as Google's public documentation says. No purchase has been tried with Google.

pub(crate) mod alone;
pub mod catalog;
mod service;
pub mod stand_in;
mod subscriptions;
mod teller;
pub mod upload;

use placewright_roles::{hex, Begun, Bill, Goods, OrderId, Platform};
use sha2::{Digest, Sha256};

use crate::asks::Asks;
use crate::{Fault, Field, FromFile, Provider, Settings, Step, Store, Teller, Use};
use service::Of;

pub use alone::handed;

/// The one base plan a subscription has in Google Play: each month, until it is cancelled.
pub const PLAN: &str = "monthly";

const APP_ID: &str = "app-id";
const SERVICE_ACCOUNT: &str = "service-account";
const LICENCE_KEY: &str = "licence-key";

const CONSOLE: &str = "https://play.google.com/console/developers";
const USERS: &str = "https://play.google.com/console/developers/users-and-permissions";

const ACCOUNTS: &str = "https://console.cloud.google.com/iam-admin/serviceaccounts";

/// What the developer's own key is for: uploading the game and making its products. Google Play
/// takes products from no account with less than every permission for the app, so it is apart
/// from the server's.
const STORE: Store = Store {
    key: Field {
        key: "store-service-account",
        label: "Key for uploads",
        hint: "{\"type\": \"service_account\", ...",
        help: "The JSON file of the account that may change your app in Google Play. Only this \
               window uses it. No build, server or player is ever given it.",
        choices: &[],
        needed: &[],
        secret: true,
        check: |text| service::Account::read(text).map(drop),
    },
    file: KEY_FILE,
    guide: &[
        Step::on(
            "Click `Enable`. If Google asks for a project first, make one with any name.",
            "Open the API",
            "https://console.cloud.google.com/apis/api/androidpublisher.googleapis.com/",
        ),
        Step::on(
            "Click `Create service account`, call it `placewright-wizard`, and click `Done`.",
            "Open service accounts",
            ACCOUNTS,
        ),
        Step::plain(
            "Click it in the list, then `Keys`, `Add key`, `Create new key`, `JSON`, `Create`. \
             The key file is downloaded.",
        ),
    ],
    invite: &[
        Step::on(
            "Click `Invite new users`, and paste this email there. If the list has it already, from \
             another game, click it in the list instead.",
            "Open Users and permissions",
            USERS,
        )
        .names_account(),
        Step::plain(
            "Under `App permissions` click `Add app`, and your game, or both if it has two apps. \
             Tick `Admin (all permissions)` and click `Apply`. Google shows a warning, which is \
             expected: the account is your own.",
        ),
        Step::plain(
            "Click `Invite user`, or `Save` if the account was there before. `Apply` alone keeps \
             nothing.",
        ),
    ],
    care: "Whoever has this file can change your apps. Move it out of Downloads to a private \
           folder, not your project's. Your other games can use it too.",
    account,
    check: |key, settings, asks| {
        let mut google = service::Google::new(key, asks)?;
        let apps = apps(settings);
        for app in &apps {
            if !google.sends_products(app)? {
                return Err(google.refused(app, Of::Products));
            }
        }
        Ok(format!(
            "This key may upload and change {}.",
            apps.join(" and ")
        ))
    },
    send: catalog::send,
    products:
        "Make no promo codes for these in Google Play, and do not feature them there. The game \
               cannot tell who such a purchase is for, so it gives nothing.",
    shared: TOO_MUCH,
};

/// Said of a server's key that may do what only the developer should.
const TOO_MUCH: &str = "The server's key can do more than the server needs: whoever got into the \
    server could publish updates and change prices. Give the server an account of its own, with \
    `View financial data` and `Manage orders and subscriptions` alone.";

const KEY_FILE: FromFile = FromFile {
    ending: "json",
    read: service::Account::short,
};

/// The email of the service account that a key is of.
fn account(key: &str) -> Option<String> {
    Some(service::Account::read(key).ok()?.email)
}

/// The most characters of an app's id.
const LONGEST_APP_ID: usize = 150;

pub struct GooglePlay;

/// The ids of the apps the game is, as the developer gave them.
fn apps(settings: &Settings) -> Vec<String> {
    let given = settings.get(APP_ID).map_or("", String::as_str);
    given.split(',').map(|app| app.trim().to_owned()).collect()
}

fn check_apps(text: &str) -> Result<(), String> {
    let is_part = |part: &str| {
        part.starts_with(|first: char| first.is_ascii_alphabetic())
            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    };
    let is_app =
        |app: &str| app.len() <= LONGEST_APP_ID && app.contains('.') && app.split('.').all(is_part);
    match text.split(',').all(|app| is_app(app.trim())) {
        true => Ok(()),
        false => Err(
            "must be the app's id in Google Play, as com.studio.mygame, or several with \
                      commas between them"
                .to_owned(),
        ),
    }
}

impl Provider for GooglePlay {
    fn name(&self) -> &'static str {
        "google-play"
    }

    fn title(&self) -> &'static str {
        "Google Play"
    }

    fn fields(&self) -> &'static [Field] {
        &[
            Field {
                key: APP_ID,
                label: "Google Play app id",
                hint: "com.studio.mygame",
                help: "The id of your app in Google Play. If the single-player game and the \
                       client are two apps there, give both ids with a comma between them.",
                choices: &[],
                needed: &[Use::Hosted, Use::Alone],
                secret: false,
                check: check_apps,
            },
            Field {
                key: SERVICE_ACCOUNT,
                label: "Google service account key",
                hint: "{\"type\": \"service_account\", ...",
                help: "The JSON file Google gives you for a key of your \
                       service account. Whoever has it can see and refund your game's orders, \
                       so only your servers are given it: no player's files hold it, and nor \
                       does the project file.",
                choices: &[],
                needed: &[Use::Hosted],
                secret: true,
                check: |text| service::Account::read(text).map(drop),
            },
            Field {
                key: LICENCE_KEY,
                label: "Google Play licence key",
                hint: "MIIBIjANBgkqhkiG9w0BAQ...",
                help: "The app's public key, which the single-player game tells a real purchase \
                       from a made-up one by: in Play Console, on the app's Monetization setup \
                       page, under Licensing. It is no secret.",
                choices: &[],
                needed: &[Use::Alone],
                secret: false,
                check: |text| alone::Licences::read(text).map(drop),
            },
        ]
    }

    fn platforms(&self) -> &'static [Platform] {
        &[Platform::Android]
    }

    /// `product_71`, `pass_71` or `subscription_71`. Google Play's ids are of small letters, digits, `_` and
    /// `.`, begin with a letter or a digit, and can never be used again.
    fn product(&self, goods: Goods, item: i64) -> Option<String> {
        Some(format!("{}_{item}", goods.name()))
    }

    fn guide(&self) -> &'static [Step] {
        const STEPS: &[Step] = &[
            Step::on(
                "Set up a payments profile, which Google pays you through: in Play Console, under \
                 `Manage account`, open `Play apps settings`, `Monetization settings`, `Payments \
                 profile`. Once it is linked it can never be changed, and Google shows the full \
                 address of a personal account that sells.",
                "Open Play Console",
                CONSOLE,
            )
            .of_store(),
            Step::on(
                "Create the app there, and upload the game's bundle, the `.aab` file of a build, \
                 to a testing track. Google lets you make products only after that.",
                "Open your apps",
                CONSOLE,
            )
            .of_store(),
            Step::on(
                "Look for `Licensing`, and copy the long text that starts with `MII` into this \
                 box. If you see a `Get started` button instead, you are on another page: open \
                 `Monetize with Play`, then `Monetization setup`.",
                "Open Monetization setup",
                "https://play.google.com/console/developers/app/monetization-setup",
            )
            .needed_for(&[Use::Alone])
            .gives(LICENCE_KEY),
            Step::on(
                "In the same Google Cloud project as for the key before, click `Create service \
                 account`, call it `game-server`, and click `Done`. It is then in the list.",
                "Open service accounts",
                ACCOUNTS,
            )
            .needed_for(&[Use::Hosted]),
            Step::plain(
                "Click it in the list, then `Keys`, `Add key`, `Create new key`, `JSON`, `Create`. \
                 A file is downloaded. Choose it here, and then move it to a private folder:",
            )
            .needed_for(&[Use::Hosted])
            .gives(SERVICE_ACCOUNT),
            Step::on(
                "Click `Invite new users`, and copy this email into the box for the address:",
                "Open Users and permissions",
                USERS,
            )
            .needed_for(&[Use::Hosted])
            .names_account(),
            Step::plain(
                "Under `App permissions` click `Add app`, and your game. Tick `View financial \
                 data` and `Manage orders and subscriptions`, and nothing else. Click `Apply`, \
                 and then `Invite user`, or `Save` if the account was there before: `Apply` \
                 alone keeps nothing.",
            )
            .needed_for(&[Use::Hosted]),
        ];
        STEPS
    }

    fn key_file(&self, key: &str) -> Option<FromFile> {
        (key == SERVICE_ACCOUNT).then_some(KEY_FILE)
    }

    fn app_ids(&self) -> Option<&'static str> {
        Some(APP_ID)
    }

    fn account(&self, settings: &Settings) -> Option<String> {
        account(settings.get(SERVICE_ACCOUNT)?)
    }

    fn store(&self) -> Option<&'static Store> {
        Some(&STORE)
    }

    fn check(&self, settings: &Settings, asks: &dyn Asks) -> Result<String, Fault> {
        let Some(key) = settings.get(SERVICE_ACCOUNT) else {
            return Ok(
                "The licence key is a key of the right kind. Google cannot be asked \
                       whether it is this app's: compare it with Play Console's."
                    .to_owned(),
            );
        };
        let mut google = service::Google::new(key, asks)?;
        let apps = apps(settings);
        for app in &apps {
            if !google.sees_purchases(app)? {
                return Err(google.refused(app, Of::Purchases));
            }
        }
        for app in &apps {
            if google.sends_products(app)? {
                return Err(Fault::warning("Can do too much", TOO_MUCH));
            }
        }
        Ok(format!(
            "Google Play knows your service account, and it may see the purchases in {}. Whether \
             it may also finish them, for which it needs \"Manage orders and subscriptions\", \
             shows at the first purchase.",
            apps.join(" and ")
        ))
    }

    fn serves(&self, _: Use) -> Result<(), &'static str> {
        Ok(())
    }

    /// A game played alone has nobody who may ask Google whether a month is paid.
    fn subscribes(&self, how: Use) -> bool {
        how == Use::Hosted
    }

    /// Any: players are asked Google Play's own price, in their own currency.
    fn takes(&self, _: &str) -> bool {
        true
    }

    fn open(&self, settings: &Settings, asks: Box<dyn Asks>) -> Box<dyn Teller> {
        Box::new(teller::Hosted::new(settings, asks))
    }

    fn open_alone(&self, settings: &Settings) -> Option<Result<Box<dyn Teller>, String>> {
        Some(alone::Alone::new(settings).map(|teller| Box::new(teller) as Box<dyn Teller>))
    }
}

/// What Google keeps with a purchase of who made it, which tells nothing of who they are:
/// Google blocks a purchase with an email address or the like in it. 64 characters at most.
fn account_of(id: &OrderId) -> String {
    let name = format!("placewright/{}/{}", id.game.0, id.user);
    hex::encode(&Sha256::digest(name)[..16])
}

/// What the app is to have Google sell for an order. Nothing is asked of Google yet.
fn begin(bill: &Bill) -> Result<Begun, String> {
    let product = GooglePlay.product(bill.goods, bill.item);
    Ok(Begun::Store {
        product: product.ok_or("Google Play sells nothing of the kind")?,
        account: account_of(&bill.order),
    })
}

/// What a purchase says it is of.
struct Tags<'a> {
    product: &'a str,
    account: &'a str,
    order: &'a str,
}

impl Tags<'_> {
    /// Whether it is the purchase of this order: why not, if it is not.
    fn are_of(&self, id: &OrderId, product: &str) -> Result<(), String> {
        let why = if self.account.is_empty() && self.order.is_empty() {
            "the purchase names no order: it was made outside the game, as with a promo code. It \
             is not given, and Google refunds it after 3 days"
        } else if self.order != id.unique {
            "the purchase is of another order"
        } else if self.account != account_of(id) {
            "the purchase is of another player"
        } else if product.is_empty() || self.product != product {
            "the purchase is of another product"
        } else {
            return Ok(());
        };
        Err(why.to_owned())
    }
}

/// Why several bought at once are not given. The game is told of one.
fn too_many(quantity: u64) -> String {
    format!(
        "{quantity} were bought at once, and a game can be given one. Google refunds it after 3 \
         days: turn multi-quantity off for the product in Play Console"
    )
}

#[cfg(test)]
mod tests;
