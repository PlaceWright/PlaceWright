//! The history of a game's sales: a line for each order that was given or declined, in a
//! store no script can open, kept for two years.
//!
//! An order's line is written before the order is removed, under the order's own id. So a
//! server that stops in between leaves the order, and whoever goes on with it finds the line
//! or writes it: there is one in the end, and never two.

use super::ledger::{orders_of_all, Goods, Order, OrderId, LEDGER};
use super::money::Money;
use crate::{DataKey, DataReply, DataRequest, Entry, GameId, ListKeys, Sorted, Version, Write};

/// The ordered store the lines are kept in, sorted by when each order was done with. Its name
/// is longer than a script may give one.
pub const SALES: &str = "placewright: the orders of this game that were given or declined";

/// The one scope of it.
pub const SALES_SCOPE: &str = "sales";

/// How long a line is kept: 2 years, in milliseconds.
pub const SALES_KEPT_MS: u64 = 2 * 365 * 24 * 60 * 60 * 1000;

/// What became of an order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It was paid, and what it is for was given.
    Given,
    /// The payment did not go through: why, as the provider says.
    Declined(String),
}

/// An order that is done with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sale {
    /// Its id, which also says who bought.
    pub id: OrderId,
    pub goods: Goods,
    /// The id of the product or the pass, and what it was called, if that is known.
    pub item: i64,
    pub name: Option<String>,
    pub robux: u64,
    /// What the player was asked to pay, and has paid if it was given; `None` where the store
    /// of their device asked its own price.
    pub amount: Option<Money>,
    /// The provider, by its name.
    pub through: String,
    /// The provider's name for the payment, and for the money it took.
    pub payment: Option<String>,
    pub receipt: Option<String>,
    /// The place it was ordered in.
    pub place: u64,
    pub ordered_ms: u64,
    /// When it was given or declined.
    pub done_ms: u64,
    pub outcome: Outcome,
}

impl Sale {
    /// The line of an order that is done with now.
    pub fn of(
        id: &OrderId,
        order: &Order,
        name: Option<String>,
        outcome: Outcome,
        done_ms: u64,
    ) -> Sale {
        Sale {
            id: id.clone(),
            goods: order.goods,
            item: order.item,
            name,
            robux: order.robux,
            amount: order.amount,
            through: order.through.clone(),
            payment: order.begun.clone(),
            receipt: order.paid.clone(),
            place: order.place,
            ordered_ms: order.made_ms,
            done_ms,
            outcome,
        }
    }

    fn key(&self) -> DataKey {
        let key = format!("{}/{}", self.id.user, self.id.unique);
        DataKey::new(self.id.game, SALES, SALES_SCOPE, key).ordered()
    }

    /// The request that writes the line, unless there is one of the order: that is then a
    /// conflict, to be handed to [`over`](Sale::over).
    pub fn request(&self, expected: Option<Version>) -> DataRequest {
        DataRequest::WriteIf {
            key: self.key(),
            expected,
            write: Write {
                user_ids: vec![self.id.user],
                ..Write::ranked(self.write(), self.done_ms as i64, self.done_ms)
            },
        }
    }

    /// Whether the line is to take the place of the one that is there: an order given after
    /// all was not declined, and a payment of a subscription may be given back.
    pub fn over(&self, there: &Entry) -> bool {
        let was = Sale::read(self.id.clone(), &there.value).map(|was| was.outcome);
        match self.goods {
            Goods::Subscription => {
                self.outcome != Outcome::Given && was.is_none_or(|was| was == Outcome::Given)
            }
            _ => self.outcome == Outcome::Given && matches!(was, Some(Outcome::Declined(_))),
        }
    }

    fn write(&self) -> Vec<u8> {
        let plain = |text: &str| text.replace(char::is_control, " ");
        let named = |name: &Option<String>| name.as_deref().map(plain).unwrap_or_default();
        let (outcome, why) = match &self.outcome {
            Outcome::Given => ("given", String::new()),
            Outcome::Declined(why) => ("declined", plain(why)),
        };
        let fields = [
            "1".to_owned(),
            outcome.to_owned(),
            why,
            self.goods.name().to_owned(),
            self.item.to_string(),
            named(&self.name),
            self.robux.to_string(),
            self.amount.map_or(0, |amount| amount.parts).to_string(),
            self.amount
                .map_or("", |amount| amount.currency())
                .to_owned(),
            plain(&self.through),
            named(&self.payment),
            named(&self.receipt),
            self.place.to_string(),
            self.ordered_ms.to_string(),
            self.done_ms.to_string(),
        ];
        fields.join("\t").into_bytes()
    }

    fn read(id: OrderId, bytes: &[u8]) -> Option<Sale> {
        let mut parts = std::str::from_utf8(bytes).ok()?.split('\t');
        if parts.next()? != "1" {
            return None;
        }
        let named = |name: &str| (!name.is_empty()).then(|| name.to_owned());
        let (outcome, why) = (parts.next()?, parts.next()?);
        Some(Sale {
            id,
            outcome: match outcome {
                "given" => Outcome::Given,
                "declined" => Outcome::Declined(why.to_owned()),
                _ => return None,
            },
            goods: Goods::named(parts.next()?)?,
            item: parts.next()?.parse().ok()?,
            name: named(parts.next()?),
            robux: parts.next()?.parse().ok()?,
            amount: {
                let amount = parts.next()?.parse().ok()?;
                match parts.next()? {
                    "" => None,
                    currency => Some(Money::new(amount, currency)?),
                }
            },
            through: parts.next()?.to_owned(),
            payment: named(parts.next()?),
            receipt: named(parts.next()?),
            place: parts.next()?.parse().ok()?,
            ordered_ms: parts.next()?.parse().ok()?,
            done_ms: parts.next()?.parse().ok()?,
        })
    }
}

/// Which sales to list, the newest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListSales {
    pub game: GameId,
    /// Only those of this user.
    pub user: Option<i64>,
    /// Only those done with from this time on, and before that one.
    pub from_ms: Option<u64>,
    pub until_ms: Option<u64>,
    /// Only what follows this one.
    pub after: Option<Sale>,
    pub limit: u32,
    pub now_ms: u64,
}

impl ListSales {
    /// The request, whose answer [`read`](ListSales::read) reads.
    pub fn request(&self) -> DataRequest {
        // One that has expired may still be there.
        let kept = self.now_ms.saturating_sub(SALES_KEPT_MS) + 1;
        DataRequest::SortedEntries(Sorted {
            game: self.game,
            store: SALES.to_owned(),
            scope: SALES_SCOPE.to_owned(),
            prefix: self
                .user
                .map_or_else(String::new, |user| format!("{user}/")),
            ascending: false,
            min: Some(self.from_ms.unwrap_or(0).max(kept) as i64),
            max: self.until_ms.map(|until| until as i64 - 1),
            after: self
                .after
                .as_ref()
                .map(|after| (after.done_ms as i64, after.key().key)),
            limit: self.limit,
        })
    }

    /// The sales in the answer.
    pub fn read(&self, reply: DataReply) -> Vec<Sale> {
        let DataReply::Entries(entries) = reply else {
            return Vec::new();
        };
        let entries = entries.into_iter();
        entries
            .filter_map(|(key, entry)| Sale::read(OrderId::of_key(self.game, &key)?, &entry.value))
            .collect()
    }
}

/// What sales come to, such as those of a day.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SalesTotals {
    pub given: u64,
    pub declined: u64,
    /// What was given, in Robux.
    pub robux: u64,
    /// What was paid for it, a sum for each currency.
    pub money: Vec<Money>,
    /// How many of those given were paid in a store that asked its own price, which is in no
    /// sum.
    pub unpriced: u64,
}

impl SalesTotals {
    pub fn add(&mut self, sale: &Sale) {
        if sale.outcome != Outcome::Given {
            self.declined += 1;
            return;
        }
        self.given += 1;
        self.robux = self.robux.saturating_add(sale.robux);
        let Some(amount) = sale.amount else {
            self.unpriced += 1;
            return;
        };
        let mut sums = self.money.iter_mut();
        match sums.find(|sum| sum.currency() == amount.currency()) {
            Some(sum) => sum.parts = sum.parts.saturating_add(amount.parts),
            None => self.money.push(amount),
        }
    }
}

/// How far an order that is still kept has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// It is written down, and its player was not shown where to pay yet.
    Made,
    /// Its player may pay, and has not as far as is known.
    Begun,
    /// It is paid, and what it is for is not given yet.
    Paid,
}

impl Order {
    pub fn stage(&self) -> Stage {
        match (&self.paid, &self.begun) {
            (Some(_), _) => Stage::Paid,
            (None, Some(_)) => Stage::Begun,
            (None, None) => Stage::Made,
        }
    }
}

/// Which orders that are still kept to list, of every user, in the order of their keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListOrders {
    pub game: GameId,
    pub user: Option<i64>,
    /// Only what follows this one.
    pub after: Option<OrderId>,
    pub limit: u32,
    pub now_ms: u64,
}

impl ListOrders {
    /// The request, whose answer [`read`](ListOrders::read) reads.
    pub fn request(&self) -> DataRequest {
        DataRequest::ListEntries(ListKeys {
            game: self.game,
            ordered: false,
            store: LEDGER.to_owned(),
            scope: Some(orders_of_all().to_owned()),
            prefix: self
                .user
                .map_or_else(String::new, |user| format!("{user}/")),
            after: self.after.as_ref().map(|after| after.key().key),
            limit: self.limit,
            exclude_deleted: true,
            now_ms: self.now_ms,
        })
    }

    /// The orders in the answer.
    pub fn read(&self, reply: DataReply) -> Vec<(OrderId, Order)> {
        let DataReply::Entries(entries) = reply else {
            return Vec::new();
        };
        let entries = entries.into_iter();
        entries
            .filter_map(|(key, entry)| {
                let id = OrderId::of_key(self.game, &key)?;
                Some((id, Order::read(&entry.value)?))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stores::data::is_engines;

    fn sale() -> Sale {
        Sale {
            id: OrderId::parse("9/42/ab12").unwrap(),
            goods: Goods::Product,
            item: 71,
            name: Some("100 coins ✦".to_owned()),
            robux: 300,
            amount: Money::new(300, "USD"),
            through: "paypal".to_owned(),
            payment: Some("5O1".to_owned()),
            receipt: Some("9AB".to_owned()),
            place: 1,
            ordered_ms: 5,
            done_ms: 9,
            outcome: Outcome::Given,
        }
    }

    #[test]
    fn a_line_is_read_as_it_was_written() {
        let given = sale();
        let declined = Sale {
            name: None,
            amount: None,
            receipt: None,
            goods: Goods::Pass,
            outcome: Outcome::Declined("the card was refused".to_owned()),
            ..sale()
        };
        for sale in [&given, &declined] {
            let read = Sale::read(sale.id.clone(), &sale.write());
            assert_eq!(read.as_ref(), Some(sale));
        }
        let named = Sale {
            name: Some("a\tb\nc".to_owned()),
            ..sale()
        };
        let read = Sale::read(named.id.clone(), &named.write()).unwrap();
        assert_eq!(read.name.as_deref(), Some("a b c"));
        for wrong in ["", "1\tgiven", "2\tgiven\t"] {
            assert_eq!(Sale::read(sale().id, wrong.as_bytes()), None);
        }
        assert!(is_engines(SALES) && is_engines(LEDGER));
    }

    #[test]
    fn a_day_is_summed_by_currency() {
        let mut totals = SalesTotals::default();
        for (parts, currency) in [(300, "USD"), (50, "EUR"), (150, "USD")] {
            totals.add(&Sale {
                amount: Money::new(parts, currency),
                ..sale()
            });
        }
        totals.add(&Sale {
            amount: None,
            ..sale()
        });
        totals.add(&Sale {
            outcome: Outcome::Declined(String::new()),
            ..sale()
        });
        assert_eq!((totals.given, totals.declined), (4, 1));
        assert_eq!((totals.robux, totals.unpriced), (1200, 1));
        let money: Vec<_> = totals.money.iter().map(Money::to_string).collect();
        assert_eq!(money, ["$4.50", "€0.50"]);
    }
}
