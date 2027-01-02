//! Purchases: the history of what was given and declined, what it comes to, and the orders
//! that are still kept. Nothing is changed here: refunds are made with the provider.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use placewright_native::worker::ask_and_wait;
use placewright_roles::{
    DataReply, DataRequest, FindPeople, Goods, ListOrders, ListSales, Money, Order, OrderId,
    Outcome, Sale, SalesTotals, Stage, UserId,
};
use serde_json::{json, Value};

use crate::panel::Shared;
use crate::query::Query;
use crate::refusal::Refusal;
use crate::wall_clock;

/// How many sales are given at once.
const PAGE: usize = 50;
/// How many are read at once where not all of them are given, and how often at most for one
/// answer: the page then asks to look further back.
const READ: u32 = 500;
const MOST_READS: usize = 10;
/// How many sales are added up at most.
const MOST_ADDED: usize = 50_000;
/// The most orders shown that are still kept.
const ORDERS: u32 = 500;
/// The most names looked up for one answer.
const NAMES: usize = 200;
/// How long a sum is given again, for a screen that asks every 2 seconds.
const TOTALS_KEPT: Duration = Duration::from_secs(10);
const MOST_TOTALS: usize = 8;

pub(crate) fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/admin/purchases", get(sales))
        .route("/v1/admin/purchases/orders", get(orders))
        .route("/v1/admin/purchases/totals", get(totals))
}

fn now() -> u64 {
    wall_clock().max(0) as u64
}

async fn ask(panel: &Shared, request: DataRequest) -> Result<DataReply, Refusal> {
    let sales = panel.desk().sales()?;
    sales
        .ask(move |store| ask_and_wait(store, request).map_err(|error| error.to_string()))
        .await
}

/// How many lines an answer has, those that cannot be read too.
fn count(reply: &DataReply) -> usize {
    match reply {
        DataReply::Entries(entries) => entries.len(),
        _ => 0,
    }
}

// ----- What they come to -----

/// What the sales of a time come to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Totals {
    pub sales: SalesTotals,
    /// Whether there were more than are added up, so that it is at least this.
    pub at_least: bool,
}

impl Totals {
    /// The money, as `$12.50 + €3.00`; empty for none.
    pub(crate) fn in_words(&self) -> String {
        let money: Vec<_> = self.sales.money.iter().map(Money::to_string).collect();
        let over = if self.at_least { "Over " } else { "" };
        match money.is_empty() {
            true => String::new(),
            false => format!("{over}{}", money.join(" + ")),
        }
    }
}

type Span = (u64, Option<u64>);

/// The sums made last.
#[derive(Default)]
pub(crate) struct KeptTotals(Vec<((Option<i64>, Span), Instant, Totals)>);

/// What was sold from a time until now, in milliseconds since 1970: today's sales, given when
/// the day of whoever looks began. `None` where each host keeps its own. It may be asked every
/// 2 seconds, and is then up to 10 seconds old.
pub(crate) async fn sales_since(panel: &Shared, from_ms: u64) -> Result<Option<Totals>, Refusal> {
    match panel.desk().is_shared() {
        true => add_up(panel, None, (from_ms, None)).await.map(Some),
        false => Ok(None),
    }
}

/// What one player ever bought, as [`sales_since`] gives it.
pub(crate) async fn sales_of(panel: &Shared, user: UserId) -> Result<Option<Totals>, Refusal> {
    match panel.desk().is_shared() {
        true => add_up(panel, Some(user.0), (0, None)).await.map(Some),
        false => Ok(None),
    }
}

/// Adds up the sales of everyone, or of one player.
async fn add_up(panel: &Shared, user: Option<i64>, span: Span) -> Result<Totals, Refusal> {
    // Held meanwhile, so that of two who ask at once one adds up.
    let mut kept = panel.desk().totals.lock().await;
    kept.0.retain(|(_, made, _)| made.elapsed() < TOTALS_KEPT);
    if let Some((.., totals)) = kept.0.iter().find(|(known, ..)| *known == (user, span)) {
        return Ok(totals.clone());
    }
    let mut list = list(panel, user, span, READ);
    let mut totals = Totals {
        sales: SalesTotals::default(),
        at_least: false,
    };
    let mut added = 0;
    loop {
        let reply = ask(panel, list.request()).await?;
        let read = count(&reply);
        let sales = list.read(reply);
        sales.iter().for_each(|sale| totals.sales.add(sale));
        added += read;
        if read < READ as usize || sales.is_empty() {
            break;
        }
        if added >= MOST_ADDED {
            totals.at_least = true;
            break;
        }
        list.after = sales.into_iter().next_back();
    }
    if kept.0.len() == MOST_TOTALS {
        kept.0.remove(0);
    }
    kept.0.push(((user, span), Instant::now(), totals.clone()));
    Ok(totals)
}

fn list(panel: &Shared, user: Option<i64>, (from, until): Span, limit: u32) -> ListSales {
    ListSales {
        game: panel.desk().game,
        user,
        from_ms: Some(from),
        until_ms: until,
        after: None,
        limit,
        now_ms: now(),
    }
}

fn span(query: &Query) -> Result<Span, Refusal> {
    Ok((query.number("from")?.unwrap_or(0), query.number("until")?))
}

async fn totals(State(panel): State<Shared>, query: Query) -> Result<Json<Value>, Refusal> {
    let Totals { sales, at_least } = add_up(&panel, None, span(&query)?).await?;
    // In one currency alone is there an average.
    let priced = sales.given - sales.unpriced;
    let average = match sales.money[..] {
        [all] if priced > 0 => Money::new((all.parts + priced / 2) / priced, all.currency()),
        _ => None,
    };
    let money = sales.money.iter().map(Money::to_string);
    Ok(Json(json!({
        "given": sales.given,
        "declined": sales.declined,
        "robux": sales.robux,
        "money": money.collect::<Vec<_>>(),
        "average": average.map(|average| average.to_string()),
        "unpriced": sales.unpriced,
        "at_least": at_least,
    })))
}

// ----- The lines -----

/// What the page looks for.
struct Wanted {
    declined: bool,
    /// Of this one player alone: what was typed is their name or their id.
    user: Option<i64>,
    /// In small letters; empty for everything.
    text: String,
    /// Who has the text in their name.
    users: HashSet<i64>,
}

impl Wanted {
    async fn read(panel: &Shared, query: &Query) -> Result<Wanted, Refusal> {
        let text = query.text("text").trim().to_lowercase();
        let mut wanted = Wanted {
            declined: query.is("declined"),
            user: None,
            users: HashSet::new(),
            text,
        };
        if wanted.text.is_empty() {
            return Ok(wanted);
        }
        let find = FindPeople {
            text: wanted.text.clone(),
            after: None,
            limit: NAMES as u32,
        };
        let found = panel.desk().people.ask(move |people| people.people(find));
        let found = found.await?;
        let mut same = found.iter().filter(|person| {
            person.user.name.to_lowercase() == wanted.text
                || person.user.user.0.to_string() == wanted.text
        });
        if let (Some(one), None) = (same.next(), same.next()) {
            wanted.user = Some(one.user.user.0);
        }
        wanted.users = found.iter().map(|person| person.user.user.0).collect();
        Ok(wanted)
    }

    /// Whether every line of the list is wanted.
    fn is_all(&self) -> bool {
        !self.declined && (self.text.is_empty() || self.user.is_some())
    }

    fn has(&self, user: i64, item: &str, names: [&Option<String>; 2]) -> bool {
        let has = |text: &str| text.to_lowercase().contains(&self.text);
        match self.user {
            Some(one) => one == user,
            None => {
                self.text.is_empty()
                    || self.users.contains(&user)
                    || has(item)
                    || names.into_iter().flatten().any(|name| has(name))
            }
        }
    }
}

/// What an item is called.
fn item_name(panel: &Shared, goods: Goods, item: i64, name: Option<&String>) -> String {
    let items = &panel.desk().items;
    let listed = || {
        let found = items.iter().find(|(g, i, _)| (*g, *i) == (goods, item));
        found.map(|(.., name)| name)
    };
    match name.or_else(listed) {
        Some(name) => name.clone(),
        None => match goods {
            Goods::Product => format!("Product {item}"),
            Goods::Pass => format!("Pass {item}"),
            Goods::Subscription => format!("Subscription {}", goods.id_text(item)),
        },
    }
}

/// A provider as people know it.
fn title(panel: &Shared, through: &str) -> String {
    let mut known = panel.desk().providers.iter();
    let found = known.find(|(name, _)| name == through);
    found.map_or(through, |(_, title)| title).to_owned()
}

/// Where the next page goes on: after this sale.
fn mark(sale: &Sale) -> String {
    format!("{}-{}", sale.done_ms, sale.id)
}

/// The sale a mark is of, as far as a list needs it.
fn marked(panel: &Shared, mark: &str) -> Result<Sale, Refusal> {
    let read = || {
        let (done, id) = mark.split_once('-')?;
        let id = OrderId::parse(id).filter(|id| id.game == panel.desk().game)?;
        Some((done.parse().ok()?, id))
    };
    let (done_ms, id) = read().ok_or_else(|| Refusal::wrong("`after` is no sale."))?;
    Ok(Sale {
        id,
        done_ms,
        goods: Goods::Product,
        item: 0,
        name: None,
        robux: 0,
        amount: None,
        through: String::new(),
        payment: None,
        receipt: None,
        place: 0,
        ordered_ms: 0,
        outcome: Outcome::Given,
    })
}

/// The names of these users, as far as they are found. What a player is called is not worth
/// failing for.
async fn names(panel: &Shared, users: impl Iterator<Item = i64>) -> HashMap<i64, String> {
    let users: HashSet<i64> = users.take(NAMES).collect();
    if users.is_empty() {
        return HashMap::new();
    }
    let found = panel.desk().people.ask(move |people| {
        let mut names = HashMap::new();
        for user in users {
            if let Some(person) = people.person(UserId(user))? {
                names.insert(user, person.user.name);
            }
        }
        Ok(names)
    });
    found.await.unwrap_or_default()
}

/// The history, the newest first, as far as it is wanted.
async fn sales(State(panel): State<Shared>, query: Query) -> Result<Json<Value>, Refusal> {
    if !panel.desk().is_shared() {
        return Ok(Json(json!({ "shared": false })));
    }
    let wanted = Wanted::read(&panel, &query).await?;
    let limit = match wanted.is_all() {
        true => PAGE as u32,
        false => READ,
    };
    let mut list = list(&panel, wanted.user, span(&query)?, limit);
    let after = query.given("after").map(|mark| marked(&panel, mark));
    list.after = after.transpose()?;
    let mut shown: Vec<Sale> = Vec::new();
    let mut more = false;
    'reads: for _ in 0..MOST_READS {
        let reply = ask(&panel, list.request()).await?;
        let is_last = count(&reply) < limit as usize;
        let read = list.read(reply);
        more = !is_last && !read.is_empty();
        let end = read.len();
        for (at, sale) in read.into_iter().enumerate() {
            let is_wanted = !wanted.declined || sale.outcome != Outcome::Given;
            let item = item_name(&panel, sale.goods, sale.item, sale.name.as_ref());
            let names = [&sale.payment, &sale.receipt];
            let is_wanted = is_wanted && wanted.has(sale.id.user, &item, names);
            list.after = Some(sale.clone());
            if is_wanted {
                shown.push(sale);
            }
            if shown.len() == PAGE {
                more |= at + 1 < end;
                break 'reads;
            }
        }
        if !more {
            break;
        }
    }
    let names = names(&panel, shown.iter().map(|sale| sale.id.user)).await;
    let lines = shown.iter().map(|sale| {
        let why = match &sale.outcome {
            Outcome::Given => None,
            Outcome::Declined(why) => Some(why),
        };
        json!({
            "state": if why.is_some() { "declined" } else { "given" },
            "why": why,
            "at": sale.done_ms,
            "user": sale.id.user,
            "name": names.get(&sale.id.user),
            "item": item_name(&panel, sale.goods, sale.item, sale.name.as_ref()),
            "robux": sale.robux,
            "amount": sale.amount.map(|amount| amount.to_string()),
            "through": title(&panel, &sale.through),
            "payment": sale.payment,
            "receipt": sale.receipt,
        })
    });
    let next = list.after.filter(|_| more);
    Ok(Json(json!({
        "shared": true,
        "sales": lines.collect::<Vec<_>>(),
        "next": next.as_ref().map(mark),
    })))
}

/// The orders that are still kept: paid and not given, and begun and not paid.
async fn orders(State(panel): State<Shared>, query: Query) -> Result<Json<Value>, Refusal> {
    let wanted = Wanted::read(&panel, &query).await?;
    let list = ListOrders {
        game: panel.desk().game,
        user: wanted.user,
        after: None,
        limit: ORDERS + 1,
        now_ms: now(),
    };
    let reply = ask(&panel, list.request()).await?;
    let more = count(&reply) > ORDERS as usize;
    let mut orders: Vec<(OrderId, Order)> = list.read(reply);
    orders.truncate(ORDERS as usize);
    orders.retain(|(id, order)| {
        let item = item_name(&panel, order.goods, order.item, None);
        wanted.has(id.user, &item, [&order.begun, &order.paid])
    });
    // Those that are paid first, then the newest, so that they are the ones with names.
    orders.sort_by_key(|(_, order)| {
        let is_paid = order.stage() == Stage::Paid;
        (!is_paid, std::cmp::Reverse(order.made_ms))
    });
    let names = names(&panel, orders.iter().map(|(id, _)| id.user)).await;
    let lines = orders.iter().map(|(id, order)| {
        json!({
            "state": if order.stage() == Stage::Paid { "paid" } else { "waiting" },
            "at": order.made_ms,
            "user": id.user,
            "name": names.get(&id.user),
            "item": item_name(&panel, order.goods, order.item, None),
            "robux": order.robux,
            "amount": order.amount.map(|amount| amount.to_string()),
            "through": title(&panel, &order.through),
            "payment": order.begun,
            "receipt": order.paid,
        })
    });
    Ok(Json(
        json!({ "orders": lines.collect::<Vec<_>>(), "more": more }),
    ))
}
