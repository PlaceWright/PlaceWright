//! The orders of a game's players and what they own, as they are kept in the game's data
//! store, where every game server that may have the player next reaches them.
//!
//! An order is written before its payment begins, and again with the provider's name for
//! the payment before the player is shown where to pay. Once it is paid it is marked so,
//! and once what it is for is given its line is written in the [history](super::sales) and it is
//! removed. So a payment that was begun is found
//! again, and so is what was paid for and not given, whatever stops in between.

use std::fmt;

use super::money::Money;
use super::subscriptions::subscription_text;
use crate::{DataKey, GameId};

/// The store they are kept in. Its name is longer than a script may give one, so no script
/// can open it.
pub const LEDGER: &str = "placewright: what the players of this game have ordered and own";

const ORDERS: &str = "orders";
const PASSES: &str = "passes";

/// How long an order nobody has paid for is kept: 4 days, in milliseconds. No provider
/// lets a player agree to one so old.
pub const UNPAID_MS: u64 = 4 * 24 * 60 * 60 * 1000;

/// Names an order among all those of every game: `game/user/unique`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OrderId {
    pub game: GameId,
    pub user: i64,
    pub unique: String,
}

impl fmt::Display for OrderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}/{}", self.game.0, self.user, self.unique)
    }
}

impl OrderId {
    /// Reads an id as it is written.
    pub fn parse(text: &str) -> Option<OrderId> {
        let mut parts = text.split('/');
        let game = GameId(parts.next()?.parse().ok()?);
        let user = parts.next()?.parse().ok()?;
        let unique = parts.next().filter(|unique| !unique.is_empty())?;
        let plain = unique.len() <= 64 && unique.bytes().all(|b| b.is_ascii_alphanumeric());
        (plain && parts.next().is_none()).then(|| OrderId {
            game,
            user,
            unique: unique.to_owned(),
        })
    }

    /// The id of the order a key of [`orders_of`] lists.
    pub fn of_key(game: GameId, key: &str) -> Option<OrderId> {
        OrderId::parse(&format!("{}/{key}", game.0))
    }

    /// Where the order is kept.
    pub fn key(&self) -> DataKey {
        let key = format!("{}/{}", self.user, self.unique);
        DataKey::new(self.game, LEDGER, ORDERS, key)
    }
}

/// The scope the orders are in, and how the keys of one user's begin.
pub fn orders_of(user: i64) -> (&'static str, String) {
    (ORDERS, format!("{user}/"))
}

/// The scope the orders of every user are in.
pub(crate) fn orders_of_all() -> &'static str {
    ORDERS
}

/// Where it is kept that a user owns a pass.
pub fn pass_key(game: GameId, user: i64, pass: i64) -> DataKey {
    DataKey::new(game, LEDGER, PASSES, format!("{user}/{pass}"))
}

/// The scope the passes are kept in that users own, and how the keys of one user's begin.
pub(crate) fn passes_of(user: i64) -> (&'static str, String) {
    (PASSES, format!("{user}/"))
}

/// What is sold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Goods {
    /// A developer product, which may be bought again and again.
    Product,
    /// A game pass, which is owned from then on.
    Pass,
    /// A subscription, which is paid each month. It has a
    /// [record](super::subscriptions::Subscription) and no order.
    Subscription,
}

impl Goods {
    pub const ALL: [Goods; 3] = [Goods::Product, Goods::Pass, Goods::Subscription];

    /// Its name, as orders and receipts have it.
    pub fn name(self) -> &'static str {
        match self {
            Goods::Product => "product",
            Goods::Pass => "pass",
            Goods::Subscription => "subscription",
        }
    }

    /// The id of one, as scripts and the developer write it.
    pub fn id_text(self, item: i64) -> String {
        match self {
            Goods::Subscription => subscription_text(item),
            _ => item.to_string(),
        }
    }

    /// What goes by that name.
    pub(crate) fn named(name: &str) -> Option<Goods> {
        Goods::ALL.into_iter().find(|goods| goods.name() == name)
    }
}

/// One order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    pub goods: Goods,
    /// The id of the product or the pass.
    pub item: i64,
    /// Its price as the game's scripts know it.
    pub robux: u64,
    /// The provider it is paid through, by its name; empty in an order from before orders
    /// said so.
    pub through: String,
    /// What the player is asked to pay; `None` where the store of their device asks its own
    /// price.
    pub amount: Option<Money>,
    /// The place it was ordered in.
    pub place: u64,
    pub made_ms: u64,
    /// The provider's name for the payment, once it has begun.
    pub begun: Option<String>,
    /// What the player's device handed in for a purchase in its store. It is the device's
    /// word, kept so that the store can be asked about it whatever stops.
    pub token: Option<String>,
    /// The provider's name for the money it took, once it has.
    pub paid: Option<String>,
}

impl Order {
    /// Whether the player pays in the store of their device.
    pub fn is_in_store(&self) -> bool {
        self.amount.is_none()
    }

    /// The order as it is kept.
    pub fn write(&self) -> Vec<u8> {
        let goods = self.goods.name();
        let plain = |name: &Option<String>| {
            let name = name.as_deref().unwrap_or_default();
            name.replace(char::is_control, " ")
        };
        let text = format!(
            "3\t{goods}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            self.item,
            self.robux,
            self.amount.map_or(0, |amount| amount.parts),
            self.amount.map_or("", |amount| amount.currency()),
            self.place,
            self.made_ms,
            plain(&self.begun),
            plain(&self.paid),
            self.through,
            plain(&self.token),
        );
        text.into_bytes()
    }

    /// Reads one that is kept.
    pub fn read(bytes: &[u8]) -> Option<Order> {
        let mut parts = std::str::from_utf8(bytes).ok()?.split('\t');
        // The second form had neither of the last two.
        if !matches!(parts.next()?, "2" | "3") {
            return None;
        }
        let goods = Goods::named(parts.next()?)?;
        let item = parts.next()?.parse().ok()?;
        let robux = parts.next()?.parse().ok()?;
        let amount = parts.next()?.parse().ok()?;
        let amount = match parts.next()? {
            "" => None,
            currency => Some(Money::new(amount, currency)?),
        };
        let named = |name: Option<&str>| {
            let name = name.filter(|name| !name.is_empty());
            name.map(str::to_owned)
        };
        Some(Order {
            goods,
            item,
            robux,
            amount,
            place: parts.next()?.parse().ok()?,
            made_ms: parts.next()?.parse().ok()?,
            begun: named(parts.next()),
            paid: named(parts.next()),
            through: parts.next().unwrap_or_default().to_owned(),
            token: named(parts.next()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_order_is_read_as_it_was_written() {
        let mut order = Order {
            goods: Goods::Product,
            item: 71,
            robux: 300,
            through: "paypal".to_owned(),
            amount: Money::new(300, "USD"),
            place: 1,
            made_ms: 5,
            begun: None,
            token: None,
            paid: None,
        };
        assert_eq!(Order::read(&order.write()), Some(order.clone()));
        order.goods = Goods::Pass;
        order.begun = Some("5O1".to_owned());
        order.paid = Some("9AB\t1".to_owned());
        let read = Order::read(&order.write()).unwrap();
        assert_eq!(read.begun.as_deref(), Some("5O1"));
        assert_eq!(read.paid.as_deref(), Some("9AB 1"));
        order.paid = None;
        order.amount = None;
        order.token = Some("a.token-of_9".to_owned());
        assert_eq!(Order::read(&order.write()), Some(order));
        assert_eq!(Order::read(b"3\tpass"), None);
        assert_eq!(Order::read(b""), None);
    }

    /// One kept by a server of before is still its player's.
    #[test]
    fn an_order_of_the_form_before_is_read() {
        let old = Order::read(b"2\tproduct\t71\t300\t300\tUSD\t1\t5\t5O1\t").unwrap();
        assert_eq!((old.through.as_str(), old.token.as_ref()), ("", None));
        assert_eq!(old.amount, Money::new(300, "USD"));
        assert_eq!(old.begun.as_deref(), Some("5O1"));
        assert_eq!(old.paid, None);
    }

    #[test]
    fn an_order_is_found_by_its_id_alone() {
        let id = OrderId {
            game: GameId(9),
            user: -4,
            unique: "ab12".to_owned(),
        };
        assert_eq!(OrderId::parse(&id.to_string()), Some(id.clone()));
        let (scope, prefix) = orders_of(-4);
        let key = id.key();
        assert_eq!(key.scope, scope);
        assert!(key.key.starts_with(&prefix));
        assert_eq!(OrderId::of_key(GameId(9), &key.key), Some(id));
        for wrong in ["", "9/4", "9/4/", "9/4/a/b", "9/x/a", "9/4/a-b", "9/4/../a"] {
            assert_eq!(OrderId::parse(wrong), None, "{wrong}");
        }
        // More than a script may name a store.
        assert!(LEDGER.chars().count() > 50);
    }
}
