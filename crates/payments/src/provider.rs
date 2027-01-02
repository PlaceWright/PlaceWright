//! The interface every payment provider is behind, and the list of them.

use std::collections::BTreeMap;

use placewright_roles::{
    Begun, Bill, Goods, Looked, Order, OrderId, Platform, Subscription, SubscriptionId, Tend,
    Tended,
};

use crate::asks::Asks;
use crate::fault::Fault;
use crate::google_play::catalog::{Prices, Sent};
use crate::google_play::GooglePlay;
use crate::guide::Step;
use crate::hosts::Job;
use crate::paypal::PayPal;
use crate::sales::Sales;

/// The provider of a game that names none.
pub const DEFAULT_PROVIDER: &str = "paypal";

/// Where a player can pay on a web page. Android is not among them: what its games sell is
/// sold by the store of the device.
pub const PAGES: &[Platform] = &[Platform::Desktop, Platform::Browser];

/// What the developer gave a provider, by [`Field::key`].
pub type Settings = BTreeMap<String, String>;

/// A way a built game is played, which decides who can ask a provider for the money.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// On the developer's servers, which keep a secret and are believed.
    Hosted,
    /// On the player's own machine alone, where a relay keeps the secret, or no secret is
    /// needed.
    Alone,
}

/// One thing a provider needs of the developer: a text in the project file, and a box in
/// the wizard.
pub struct Field {
    /// Its key in the provider's table of the project file.
    pub key: &'static str,
    /// What the wizard calls it.
    pub label: &'static str,
    /// An example, shown in the box while it is empty. One that ends in `...` is only how a
    /// long text begins.
    pub hint: &'static str,
    /// What it is for.
    pub help: &'static str,
    /// What there is to choose from, each with what the wizard calls it, the first being
    /// what a game that says nothing has; empty for a text of the developer's own.
    pub choices: &'static [(&'static str, &'static str)],
    /// The ways of playing it is needed for. What a game played alone needs goes to its
    /// relay, and never to the player; or, for a provider that needs no relay, into the game's
    /// pack, and is then no secret.
    pub needed: &'static [Use],
    /// Whether nobody but the developer may see it. It is kept out of the project file and
    /// of everything a player is given.
    pub secret: bool,
    /// Whether a text will do, and if not why, as the end of `it ...`.
    pub check: fn(&str) -> Result<(), String>,
}

impl Field {
    /// What is given for it, or its first choice; `None` for what is still to be given.
    pub fn given<'a>(&self, settings: &'a Settings) -> Option<&'a str> {
        let given = settings.get(self.key).map(String::as_str);
        let given = given.filter(|given| !given.is_empty());
        given.or_else(|| self.choices.first().map(|(value, _)| *value))
    }

    /// Whether it is needed for one of these.
    pub fn is_for(&self, uses: &[Use]) -> bool {
        self.needed.iter().any(|one| uses.contains(one))
    }
}

/// How a field is given by a file the service made for the developer, who picks it and
/// pastes nothing.
pub struct FromFile {
    /// What its name ends in, as `json`.
    pub ending: &'static str,
    /// What is given of such a file's text: one run of characters with no space or line in
    /// it, so that it can be remembered as a secret is. Why it will not do, as
    /// [`Field::check`] says it, tells nothing of what is in the file.
    pub read: fn(&str) -> Result<String, String>,
}

/// Puts what a game sells in a store, with the key for it:
/// [`crate::google_play::catalog::send`].
pub type Sends = fn(&str, &Settings, &Sales, &str, Prices, &Job<'_>) -> Result<Sent, Fault>;

/// The store of a provider in which each thing sold has to be before it can be bought, and the
/// key that puts it there. The key is the developer's own and no setting of the project's, so
/// nothing that is built or run is ever given it.
pub struct Store {
    pub key: Field,
    /// How the key is given by a file.
    pub file: FromFile,
    /// How a developer comes by it, and what they do with its account after that.
    pub guide: &'static [Step],
    pub invite: &'static [Step],
    /// Why it is to be kept with care.
    pub care: &'static str,
    /// What the store knows the key's account by, which is no secret.
    pub account: fn(&str) -> Option<String>,
    /// Asks the store whether the key may send. Nothing is changed there.
    pub check: fn(&str, &Settings, &dyn Asks) -> Result<String, Fault>,
    pub send: Sends,
    /// What the developer is not to do with the products there.
    pub products: &'static str,
    /// What is wrong with a game's server being given the same account.
    pub shared: &'static str,
}

/// A service that takes players' money.
pub trait Provider: Send + Sync {
    /// Its name in the project file, of small letters.
    fn name(&self) -> &'static str;

    /// Its name as people know it.
    fn title(&self) -> &'static str;

    fn fields(&self) -> &'static [Field];

    /// The platforms whose players pay through it. Where two of a game's providers serve one,
    /// its players pay through the first.
    fn platforms(&self) -> &'static [Platform];

    /// For one that sells by a store of the player's device, the store's own name for a product
    /// or a pass: the store asks its own price then, and [`Teller::begin`] gives
    /// [`Begun::Store`]. `None`, for all of them, for one with a page to pay on.
    fn product(&self, _: Goods, _: i64) -> Option<String> {
        None
    }

    /// How a developer gets what the fields ask for.
    fn guide(&self) -> &'static [Step];

    /// How the field of that key is given by a file, for one that is.
    fn key_file(&self, _key: &str) -> Option<FromFile> {
        None
    }

    /// The key of the field that holds the ids of the game's apps on Android, with commas
    /// between them, for one that goes by them.
    fn app_ids(&self) -> Option<&'static str> {
        None
    }

    /// The name of the account that the settings have a key of, if they have one, which is no
    /// secret and is given to others.
    fn account(&self, _: &Settings) -> Option<String> {
        None
    }

    /// Its store, for one in whose each thing has to be before it can be sold.
    fn store(&self) -> Option<&'static Store> {
        None
    }

    /// Asks the provider whether it knows the developer by these settings: what is so, or
    /// what is wrong.
    fn check(&self, settings: &Settings, asks: &dyn Asks) -> Result<String, Fault>;

    /// Its module of the relay, in JavaScript, which takes the payments of a game played
    /// alone: `open`, as `relay.mjs` calls it.
    fn relay(&self) -> Option<&'static str> {
        None
    }

    /// Whether players can pay through it in a game played so: why not, as a sentence, if
    /// they cannot.
    fn serves(&self, how: Use) -> Result<(), &'static str>;

    /// Whether players can subscribe through it in a game played so, to be charged each month.
    /// Its [`Teller`] then begins a [`Goods::Subscription`] and does what [`Teller::tend`] says.
    fn subscribes(&self, _: Use) -> bool {
        false
    }

    /// Where its customers cancel a subscription themselves, in words that go after "cancel it".
    fn cancelled_at(&self) -> Option<&'static str> {
        None
    }

    /// Whether it takes a currency, by its code.
    fn takes(&self, currency: &str) -> bool;

    /// Goes to work with a developer's settings.
    fn open(&self, settings: &Settings, asks: Box<dyn Asks>) -> Box<dyn Teller>;

    /// For one that sells in a game played alone with no relay, by the store of the device:
    /// goes to work there, with the settings that are for [`Use::Alone`]. It can ask nobody, and
    /// says [`Looked::ToFinish`] where another would take the money. `None` for one that needs
    /// a relay.
    fn open_alone(&self, _: &Settings) -> Option<Result<Box<dyn Teller>, String>> {
        None
    }

    /// For one with a relay whose players can subscribe there: what ends all of a game's
    /// subscriptions, by the developer's own settings.
    fn closer(&self, _: &Settings, _: Box<dyn Asks>) -> Option<Box<dyn Closer>> {
        None
    }
}

/// A subscription begun through a game's relay that its provider may still charge for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Renewed {
    /// The number of the subscription's id.
    pub item: i64,
    /// The provider's name for it.
    pub name: String,
}

/// What ends the subscriptions of a game played alone, whose records are with its players.
pub trait Closer {
    /// Those of a game that may still be charged for, as its provider lists them.
    fn renewed(&mut self, game: u64) -> Result<Vec<Renewed>, String>;

    /// Has one of them not charged for any more; asked again, it is as it was. Gives why it may
    /// still be charged for.
    fn cancel(&mut self, game: u64, one: &Renewed) -> Result<(), String>;
}

/// A provider at work for one developer, on a thread that may wait for it.
pub trait Teller: Send {
    /// Begins the payment of an order. The same order begun twice is one payment.
    fn begin(&mut self, bill: &Bill) -> Result<Begun, String>;

    /// Says how the payment of an order that has begun stands, and takes the money if the
    /// player has agreed to pay. It is taken once, however often this is called, and by
    /// whichever server: asked again after that, it is as paid as before.
    ///
    /// For a store of the player's device, [`Order::token`] is all there is to ask by, and is
    /// the device's word. Before anything is taken it must be found that the store knows the
    /// purchase, and that it is of this order: of its product ([`Order::begun`]), with the
    /// account and the order the device was told to have kept with it. One that is not is
    /// [`Looked::NotIts`]. Finishing the purchase with the store is part of taking the money.
    fn look(&mut self, id: &OrderId, order: &Order) -> Looked;

    /// Does what is asked with a subscription that was begun, and says how it stands. Each
    /// may be asked again, by whichever server, and is done once.
    ///
    /// It must be found that the subscription is the one the record was begun with: of its
    /// user, its order and its terms. What is not is [`Tended::Gone`], as long as nobody can be
    /// charged for it; where that is not sure it is [`Tended::Unknown`]. Nothing may be taken
    /// before [`Tend::Begin`].
    fn tend(&mut self, _: &SubscriptionId, _: &Subscription, _: Tend, _now_ms: u64) -> Tended {
        Tended::Unknown("its provider sells no subscriptions".to_owned())
    }
}

/// The providers a game may choose.
pub fn providers() -> &'static [&'static dyn Provider] {
    &[&PayPal, &GooglePlay]
}

/// Providers that are written and that no game can choose yet, as a part they need is still to
/// be built: a project file that names one is told so. To let games choose one, move it to
/// [`providers`].
pub fn planned() -> &'static [&'static dyn Provider] {
    &[]
}

/// The provider of that name.
pub fn provider(name: &str) -> Option<&'static dyn Provider> {
    let mut all = providers().iter().copied();
    all.find(|provider| provider.name() == name)
}

/// Who of a game's providers a player on a platform pays through: the first that serves it.
pub fn serving(
    chosen: impl IntoIterator<Item = &'static dyn Provider>,
    platform: Platform,
) -> Option<&'static dyn Provider> {
    let mut chosen = chosen.into_iter();
    chosen.find(|one| one.platforms().contains(&platform))
}

/// The environment variable a secret may be given in, as `PLACEWRIGHT_PAYPAL_SECRET`.
pub fn env_var(provider: &dyn Provider, field: &Field) -> String {
    let name = format!("PLACEWRIGHT_{}_{}", provider.name(), field.key);
    name.to_ascii_uppercase().replace('-', "_")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_provider_can_be_chosen_by_its_name() {
        assert!(provider(DEFAULT_PROVIDER).is_some());
        assert!(provider("nobody").is_none());
        for one in planned() {
            assert!(provider(one.name()).is_none());
        }
        for one in providers() {
            assert_eq!(provider(one.name()).map(Provider::name), Some(one.name()));
        }
        for one in providers().iter().chain(planned()) {
            let plain = |byte: u8| byte.is_ascii_lowercase() || byte == b'-';
            assert!(one.name().bytes().all(plain));
            assert!(one.takes(placewright_roles::DEFAULT_CURRENCY));
            assert!(!one.platforms().is_empty());
            for step in one.guide() {
                assert!(step
                    .page
                    .is_none_or(|(_, page)| page.starts_with("https://")));
            }
            let has = |key: &str| one.fields().iter().any(|field| field.key == key);
            assert!(one.app_ids().is_none_or(has));
            for field in one.fields() {
                let is_whole = !field.hint.ends_with("...");
                assert_eq!(
                    (field.check)(field.hint).is_ok(),
                    is_whole,
                    "{}",
                    field.hint
                );
                for (value, _) in field.choices {
                    assert!((field.check)(value).is_ok(), "{value}");
                }
                // A player's machine keeps no secret: a relay does.
                let is_kept = field.secret && field.is_for(&[Use::Alone]);
                assert!(!is_kept || one.relay().is_some());
                // Nothing is asked for that is of no use.
                for how in field.needed {
                    assert!(one.serves(*how).is_ok());
                }
            }
        }
    }
}
