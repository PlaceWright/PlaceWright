//! The table `[purchases]`: how players pay, what a Robux is worth, and what the game
//! sells. A game may have several providers, each for the platforms it serves, and each with
//! a table of its own. What a provider needs of the developer is the provider's own to say, in
//! `placewright_payments`; here its settings are checked and kept as it declares them.

use std::collections::BTreeMap;
use std::fmt;

use placewright_payments::{
    amount, env_var, planned, provider, providers, serving, Field, Item as Sale, Provider,
    Relay as Reached, Sales, Settings, Use, DEFAULT_PROVIDER,
};
use placewright_roles::{subscription_number, Goods, Money, Platform};
use toml_edit::{Array, ArrayOfTables, Item, Table, TableLike};

use super::relay::{self, Relay};
use super::{put, put_ids, put_text, Checker, Note, Outputs, ProjectError, LARGEST_ID};

/// The most Robux one thing may cost, as on Roblox.
pub const MOST_ROBUX: u64 = 1_000_000_000;

/// The longest name of what is sold, in characters.
pub const MOST_SALE_NAME: usize = 100;

const FIELDS: [(&str, bool); 14] = [
    ("provider", true),
    ("providers", true),
    ("currency", true),
    ("robux", true),
    ("experience", true),
    ("standalone", true),
    ("skipped-products", true),
    ("skipped-passes", true),
    ("skipped-subscriptions", true),
    ("premium", true),
    ("products", true),
    ("passes", true),
    ("subscriptions", true),
    ("relay", true),
];
const SALE_FIELDS: [(&str, bool); 6] = [
    ("id", true),
    ("name", true),
    ("description", true),
    ("robux", true),
    ("icon", true),
    ("fetched", true),
];

/// What a subscription has beside those.
const PRICE: (&str, bool) = ("price", true);

/// Where the file lists what is sold of one kind.
pub fn list_of(goods: Goods) -> &'static str {
    match goods {
        Goods::Product => "products",
        Goods::Pass => "passes",
        Goods::Subscription => "subscriptions",
    }
}

/// The id of what is sold as the file and the scripts have it.
pub fn id_text(goods: Goods, id: u64) -> String {
    goods.id_text(i64::try_from(id).unwrap_or(0))
}

/// Reads the id of a subscription, as `EXP-11111111`.
pub fn subscription_id(text: &str) -> Option<u64> {
    let number = subscription_number(text.trim())?;
    u64::try_from(number).ok()
}

/// How a game's players buy what it sells.
#[derive(Clone, Debug, PartialEq)]
pub struct Purchases {
    /// The providers that take their money, one at least. A player pays through the first
    /// that serves the platform they play on.
    through: Vec<Paid>,
    pub sales: Sales,
    /// The game's id on Roblox, which its products and passes are looked up by.
    pub experience: Option<u64>,
    /// The products and the passes the scripts name that the developer took off the list.
    pub skipped_products: Vec<u64>,
    pub skipped_passes: Vec<u64>,
    pub skipped_subscriptions: Vec<u64>,
    /// Whether a game played on the player's own machine sells anything. One that does not
    /// needs no relay.
    pub sells_alone: bool,
    /// What a game played on the player's own machine sells through.
    pub relay: Relay,
}

/// A provider of a game's, with what it was told.
#[derive(Clone, Debug, PartialEq)]
pub struct Paid {
    of: Chosen,
    /// What it was told, by [`Field::key`]; one not given is not in it. Its secrets are here
    /// only while the program runs: the file never has them.
    pub settings: Told,
}

impl Paid {
    fn new(provider: &'static dyn Provider) -> Paid {
        Paid {
            of: Chosen(provider),
            settings: Told::default(),
        }
    }

    pub fn provider(&self) -> &'static dyn Provider {
        self.of.0
    }

    /// What it needs for a game played in these ways.
    pub fn fields(&self, uses: &[Use]) -> impl Iterator<Item = &'static Field> {
        let uses = uses.to_vec();
        let fields = self.provider().fields().iter();
        fields.filter(move |field| field.is_for(&uses))
    }

    /// Whether it sells in the game played alone with no relay, by the store of the device.
    pub fn sells_by_device(&self) -> bool {
        self.provider().relay().is_none() && self.provider().serves(Use::Alone).is_ok()
    }

    /// Those of [`fields`](Self::fields) that are not given, or will not do.
    pub fn missing_fields(&self, uses: &[Use]) -> Vec<&'static Field> {
        let fails = |field: &&'static Field| {
            let given = field.given(&self.settings);
            given.is_none_or(|given| (field.check)(given).is_err())
        };
        self.fields(uses).filter(fails).collect()
    }
}

/// A provider, which is the one of its name.
#[derive(Clone, Copy)]
struct Chosen(&'static dyn Provider);

impl PartialEq for Chosen {
    fn eq(&self, other: &Chosen) -> bool {
        self.0.name() == other.0.name()
    }
}

impl fmt::Debug for Chosen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0.name())
    }
}

/// What a provider was told, printed by its keys alone, as some of it is secret.
#[derive(Clone, Default, PartialEq)]
pub struct Told(pub Settings);

impl std::ops::Deref for Told {
    type Target = Settings;
    fn deref(&self) -> &Settings {
        &self.0
    }
}

impl std::ops::DerefMut for Told {
    fn deref_mut(&mut self) -> &mut Settings {
        &mut self.0
    }
}

impl fmt::Debug for Told {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.0.keys()).finish()
    }
}

impl Default for Purchases {
    fn default() -> Purchases {
        Purchases {
            through: vec![Paid::new(
                provider(DEFAULT_PROVIDER).unwrap_or(providers()[0]),
            )],
            sales: Sales::default(),
            experience: None,
            skipped_products: Vec::new(),
            skipped_passes: Vec::new(),
            skipped_subscriptions: Vec::new(),
            sells_alone: true,
            relay: Relay::default(),
        }
    }
}

impl Purchases {
    /// Those of a project's ways of playing that the game sells in.
    pub fn sells_in(&self, mut uses: Vec<Use>) -> Vec<Use> {
        uses.retain(|how| *how != Use::Alone || self.sells_alone);
        uses
    }

    /// The ways of playing these outputs have whose players pay through a provider: none for
    /// one that serves no output that sells.
    pub fn uses_of(&self, provider: &dyn Provider, outputs: &Outputs) -> Vec<Use> {
        self.sells_in(outputs.uses_on(provider.platforms()))
    }

    /// The relay that a game played alone is built with.
    pub fn relay_used(&self) -> Option<&Reached> {
        self.relay.at.as_ref().filter(|_| self.sells_alone)
    }

    /// What sells by the store of the device in a game played alone, and what the game is built
    /// with for each: its settings for [`Use::Alone`], of which none is a secret. One that is not
    /// told all of them is left out.
    pub fn stores_used(&self) -> BTreeMap<String, Settings> {
        let used = self.through.iter().filter(|paid| {
            self.sells_alone
                && paid.sells_by_device()
                && paid.missing_fields(&[Use::Alone]).is_empty()
        });
        let given = |paid: &Paid| {
            let fields = paid.fields(&[Use::Alone]).filter(|field| !field.secret);
            fields
                .filter_map(|field| {
                    let given = field.given(&paid.settings)?;
                    Some((field.key.to_owned(), given.to_owned()))
                })
                .collect()
        };
        used.map(|paid| (paid.provider().name().to_owned(), given(paid)))
            .collect()
    }

    /// The providers chosen, in their order.
    pub fn through(&self) -> &[Paid] {
        &self.through
    }

    pub fn through_mut(&mut self) -> &mut [Paid] {
        &mut self.through
    }

    /// Chooses the providers. One that was chosen before keeps what it was told; with none
    /// named, all stay.
    pub fn choose(&mut self, chosen: &[&'static dyn Provider]) {
        if chosen.is_empty() {
            return;
        }
        let old = std::mem::take(&mut self.through);
        for provider in chosen {
            let same = |paid: &&Paid| paid.provider().name() == provider.name();
            if self.through.iter().any(|paid| same(&paid)) {
                continue;
            }
            let kept = old.iter().find(same).cloned();
            self.through
                .push(kept.unwrap_or_else(|| Paid::new(*provider)));
        }
    }

    /// Who a player on a platform pays through; `None` where nothing can be bought.
    pub fn serving(&self, platform: Platform) -> Option<&'static dyn Provider> {
        serving(self.through.iter().map(Paid::provider), platform)
    }

    /// The provider whose payments the relay takes: the first that has one.
    pub fn relayed(&self) -> Option<&Paid> {
        let has_relay = |paid: &&Paid| {
            paid.provider().relay().is_some() && paid.provider().serves(Use::Alone).is_ok()
        };
        self.through.iter().find(has_relay)
    }

    /// Takes over what the providers of another were told, and its relay's host: what a
    /// project file just written does not say of them.
    pub fn take_told(&mut self, from: &mut Purchases) {
        for paid in &mut self.through {
            let mut from = from.through.iter_mut();
            if let Some(from) = from.find(|one| one.of == paid.of) {
                paid.settings = std::mem::take(&mut from.settings);
            }
        }
        self.relay.told = std::mem::take(&mut from.relay.told);
    }

    /// What is on the list of one kind.
    pub fn items(&self, goods: Goods) -> &Vec<Sale> {
        self.sales.items(goods)
    }

    pub fn items_mut(&mut self, goods: Goods) -> &mut Vec<Sale> {
        self.sales.items_mut(goods)
    }

    /// The ids taken off the list.
    pub fn skipped_mut(&mut self, goods: Goods) -> &mut Vec<u64> {
        match goods {
            Goods::Product => &mut self.skipped_products,
            Goods::Pass => &mut self.skipped_passes,
            Goods::Subscription => &mut self.skipped_subscriptions,
        }
    }

    pub fn skipped(&self, goods: Goods) -> &[u64] {
        match goods {
            Goods::Product => &self.skipped_products,
            Goods::Pass => &self.skipped_passes,
            Goods::Subscription => &self.skipped_subscriptions,
        }
    }

    /// Takes each secret that is not given yet from `var`, by the name [`env_var`] gives:
    /// the project file never has them.
    pub fn take_secrets(&mut self, var: impl Fn(&str) -> Option<String>) {
        for paid in &mut self.through {
            let provider = paid.provider();
            for field in provider.fields().iter().filter(|field| field.secret) {
                if paid.settings.contains_key(field.key) {
                    continue;
                }
                let given = var(&env_var(provider, field)).map(|given| given.trim().to_owned());
                if let Some(given) = given.filter(|given| !given.is_empty()) {
                    paid.settings.insert(field.key.to_owned(), given);
                }
            }
        }
    }
}

/// Whether a provider takes a currency: why not, if it does not.
pub fn check_currency(provider: &dyn Provider, currency: &str) -> Result<(), String> {
    let taken = |code: &&str| provider.takes(code);
    if Money::currencies().any(|code| code == currency && taken(&code)) {
        return Ok(());
    }
    let all: Vec<_> = Money::currencies().filter(taken).collect();
    Err(format!(
        "purchases.currency must be one {} takes, by its code: {}",
        provider.title(),
        all.join(", ")
    ))
}

/// Whether one Robux may be worth so much: why not, if it may not.
pub fn check_worth(robux: f64) -> Result<(), &'static str> {
    if robux.is_finite() && robux > 0.0 && robux <= 1_000_000.0 {
        return Ok(());
    }
    Err("purchases.robux must be what one Robux is worth, a number above 0, as robux = 0.01")
}

impl Checker<'_> {
    pub(super) fn purchases(
        &self,
        root: &dyn TableLike,
        notes: &mut Vec<Note>,
    ) -> Result<Purchases, ProjectError> {
        let mut purchases = Purchases::default();
        let within = "purchases";
        let Some(table) = self.table(root, within, false)? else {
            return Ok(purchases);
        };
        // Each provider has a table of its own.
        let mut known = FIELDS.to_vec();
        known.extend(self.providers.iter().map(|one| (one.name(), true)));
        self.note_fields(table, "purchases.", &known, notes);
        let chosen = self.chosen(table)?;
        purchases.choose(&chosen);
        for paid in &mut purchases.through {
            self.told(table, paid, notes)?;
        }
        let sales = &mut purchases.sales;
        let how = "a currency's code, as currency = \"USD\"";
        if let Some(currency) = self.string(table, within, "currency", how)? {
            for paid in &purchases.through {
                check_currency(paid.provider(), &currency)
                    .map_err(|why| self.error(self.value_line(table, "currency"), &why))?;
            }
            sales.currency = currency;
        }
        if let Some(item) = table.get("robux") {
            let whole = item.as_integer().map(|whole| whole as f64);
            let worth = item.as_float().or(whole).unwrap_or(0.0);
            check_worth(worth).map_err(|why| self.error(self.value_line(table, "robux"), why))?;
            sales.robux = worth;
        }
        for goods in Goods::ALL {
            let (from, currency) = (list_of(goods), sales.currency.clone());
            *sales.items_mut(goods) = self.sales(table, from, goods, &currency, notes)?;
        }
        let how = "the id of one of [[purchases.subscriptions]], as premium = \"EXP-11111111\"";
        if let Some(premium) = self.string(table, within, "premium", how)? {
            let id = subscription_id(&premium);
            let id = id.filter(|id| sales.subscriptions.iter().any(|one| one.id == *id));
            if id.is_none() {
                let why = format!("{within}.premium must be {how}");
                return Err(self.error(self.value_line(table, "premium"), &why));
            }
            sales.premium = id;
        }
        purchases.experience = self.integer(table, within, "experience", 1, LARGEST_ID)?;
        purchases.skipped_products = self.ids(table, within, "skipped-products")?;
        purchases.skipped_passes = self.ids(table, within, "skipped-passes")?;
        purchases.skipped_subscriptions = self.skipped(table, within)?;
        purchases.sells_alone = self.boolean(table, within, "standalone")?.unwrap_or(true);
        purchases.relay = self.relay(table, notes)?;
        Ok(purchases)
    }

    /// The providers `provider` or `providers` names; none for a game that names none.
    fn chosen(&self, table: &dyn TableLike) -> Result<Vec<&'static dyn Provider>, ProjectError> {
        let within = "purchases";
        let names: Vec<_> = self.providers.iter().map(|one| one.name()).collect();
        let names = names.join(", ");
        let find = |name: &str, field: &str, line: Option<usize>, how: &str| {
            let mut all = self.providers.iter().copied();
            all.find(|one| one.name() == name).ok_or_else(|| {
                let mut others = planned().iter().chain(providers());
                let planned = others.find(|one| one.name() == name);
                let why = match planned {
                    Some(one) => format!(
                        "{within}.{field} names {}, which is not built yet: no game can sell \
                         through it. Leave it out",
                        one.title()
                    ),
                    None => format!("{within}.{field} must be {how}"),
                };
                self.error(line, &why)
            })
        };
        let Some(list) = table.get("providers") else {
            let how = format!("one of these: {names}, as provider = \"{DEFAULT_PROVIDER}\"");
            let Some(name) = self.string(table, within, "provider", &how)? else {
                return Ok(Vec::new());
            };
            let line = self.value_line(table, "provider");
            return Ok(vec![find(&name, "provider", line, &how)?]);
        };
        let line = self.value_line(table, "providers");
        if table.contains_key("provider") {
            let why = "purchases has both provider and providers. Keep providers, with all of them";
            return Err(self.error(line, why));
        }
        let how = format!("a list of these: {names}, as providers = [\"{DEFAULT_PROVIDER}\"]");
        let wrong = || self.error(line, &format!("{within}.providers must be {how}"));
        let list = list.as_array().filter(|list| !list.is_empty());
        let mut chosen: Vec<&'static dyn Provider> = Vec::new();
        for name in list.ok_or_else(wrong)? {
            let name = name.as_str().ok_or_else(wrong)?;
            let one = find(name, "providers", line, &how)?;
            if chosen.iter().any(|other| other.name() == name) {
                let why = format!("{within}.providers names {name} twice. Keep one of them");
                return Err(self.error(line, &why));
            }
            chosen.push(one);
        }
        Ok(chosen)
    }

    /// What a provider's own table tells it.
    fn told(
        &self,
        purchases: &dyn TableLike,
        paid: &mut Paid,
        notes: &mut Vec<Note>,
    ) -> Result<(), ProjectError> {
        let chosen = paid.provider();
        let own = format!("purchases.{}", chosen.name());
        let Some(settings) = self.table(purchases, chosen.name(), false)? else {
            return Ok(());
        };
        let fields: Vec<_> = chosen.fields().iter().map(|one| (one.key, true)).collect();
        self.note_fields(settings, &format!("{own}."), &fields, notes);
        for field in chosen.fields() {
            if field.secret && settings.contains_key(field.key) {
                let why = format!(
                    "{own}.{} may not be in this file, which others may come to have. Take it \
                     out, and give it in the wizard, or as {} when you build",
                    field.key,
                    env_var(chosen, field)
                );
                return Err(self.error(self.value_line(settings, field.key), &why));
            }
            let how = format!("{} = \"{}\"", field.key, field.hint);
            let given = self.string(settings, &own, field.key, &how)?;
            let Some(given) = given.filter(|given| !given.is_empty()) else {
                continue;
            };
            if let Err(why) = (field.check)(&given) {
                let why = format!("{own}.{} {why}", field.key);
                return Err(self.error(self.value_line(settings, field.key), &why));
            }
            paid.settings.insert(field.key.to_owned(), given);
        }
        Ok(())
    }

    /// The subscriptions taken off the list.
    fn skipped(&self, table: &dyn TableLike, within: &str) -> Result<Vec<u64>, ProjectError> {
        let field = "skipped-subscriptions";
        let Some(item) = table.get(field) else {
            return Ok(Vec::new());
        };
        let ids = item.as_array().and_then(|list| {
            let ids = list.iter().map(|id| subscription_id(id.as_str()?));
            ids.collect::<Option<Vec<_>>>()
        });
        ids.ok_or_else(|| {
            let why = format!("{within}.{field} must be a list, as {field} = [\"EXP-11111111\"]");
            self.error(self.value_line(table, field), &why)
        })
    }

    /// The id of an entry, as its list has ids.
    fn sale_id(
        &self,
        one: &Table,
        within: &str,
        goods: Goods,
    ) -> Result<Option<u64>, ProjectError> {
        if goods != Goods::Subscription {
            return self.integer(one, within, "id", 1, LARGEST_ID);
        }
        let how = "what the scripts call it, as id = \"EXP-11111111\"";
        let Some(text) = self.string(one, within, "id", how)? else {
            return Ok(None);
        };
        let id = subscription_id(&text).ok_or_else(|| {
            let why = format!("{within}.id must be {how}");
            self.error(self.value_line(one, "id"), &why)
        })?;
        Ok(Some(id))
    }

    /// The price of a subscription in real money.
    fn money(
        &self,
        one: &Table,
        within: &str,
        currency: &str,
    ) -> Result<Option<String>, ProjectError> {
        let Some(item) = one.get(PRICE.0) else {
            return Ok(None);
        };
        let wrong = |why: String| self.error(self.value_line(one, PRICE.0), &why);
        if one.contains_key("robux") {
            return Err(wrong(format!(
                "{within} has both robux and price. Keep the one it is sold for"
            )));
        }
        let given = amount(item);
        given
            .filter(|text| is_price(text, currency))
            .map(Some)
            .ok_or_else(|| {
                wrong(format!(
                "{within}.price must be what it costs each month in {currency}, as price = \"4.99\""
            ))
            })
    }

    /// The entries of one kind, such as those of `[[purchases.products]]`.
    fn sales(
        &self,
        table: &dyn TableLike,
        list: &str,
        goods: Goods,
        currency: &str,
        notes: &mut Vec<Note>,
    ) -> Result<Vec<Sale>, ProjectError> {
        let within = format!("purchases.{list}");
        let Some(item) = table.get(list) else {
            return Ok(Vec::new());
        };
        let Some(array) = item.as_array_of_tables() else {
            let why = format!(
                "{within} must be a list of tables, each written [[{within}]] on a line of its own"
            );
            return Err(self.error(self.value_line(table, list), &why));
        };
        let mut sales: Vec<Sale> = Vec::new();
        for one in array {
            let is_monthly = goods == Goods::Subscription;
            let mut known = SALE_FIELDS.to_vec();
            known.extend(is_monthly.then_some(PRICE));
            self.note_fields(one, &format!("{within}."), &known, notes);
            let id = self.sale_id(one, &within, goods)?.ok_or_else(|| {
                let as_in = match is_monthly {
                    true => "\"EXP-11111111\"",
                    false => "123456",
                };
                let why = format!(
                    "this has no id. Give it the one the game's scripts sell it by, as \
                     id = {as_in}"
                );
                self.error(self.line(one.span()), &why)
            })?;
            if sales.iter().any(|sale| sale.id == id) {
                let id = id_text(goods, id);
                let why = format!("two of [[{within}]] have the id {id}. Keep one of them");
                return Err(self.error(self.value_line(one, "id"), &why));
            }
            let text = |field: &str| {
                let how = format!("{field} = \"100 coins\"");
                self.string(one, &within, field, &how)
                    .map(Option::unwrap_or_default)
            };
            let name = text("name")?;
            if name.chars().count() > MOST_SALE_NAME {
                let why = format!("{within}.name may have {MOST_SALE_NAME} characters at most");
                return Err(self.error(self.value_line(one, "name"), &why));
            }
            sales.push(Sale {
                id,
                name,
                description: text("description")?,
                robux: self.integer(one, &within, "robux", 1, MOST_ROBUX)?,
                money: match is_monthly {
                    true => self.money(one, &within, currency)?,
                    false => None,
                },
                icon: self.integer(one, &within, "icon", 1, LARGEST_ID)?,
                fetched: self.boolean(one, &within, "fetched")?.unwrap_or_default(),
            });
        }
        Ok(sales)
    }
}

/// Writes the table, if it says anything or was there.
pub(super) fn write(root: &mut Table, purchases: &Purchases) {
    let usual = Purchases::default();
    // A secret given is not said here, so it is no reason for a table.
    let mut open = purchases.clone();
    let secret = |fields: &[Field], key: &str| {
        let mut fields = fields.iter();
        fields.any(|field| field.secret && field.key == key)
    };
    for paid in &mut open.through {
        let own = paid.provider().fields();
        paid.settings.retain(|key, _| !secret(own, key));
    }
    let host = purchases.relay.host().fields();
    open.relay.told.retain(|key, _| !secret(host, key));
    if !root.contains_key("purchases") && open == usual {
        return;
    }
    let table = root.entry("purchases").or_insert_with(toml_edit::table);
    let Some(table) = table.as_table_like_mut() else {
        return;
    };
    // Always said, so that the file reads by itself.
    write_chosen(table, &purchases.through);
    let sales = &purchases.sales;
    put(table, "currency", false, sales.currency.as_str().into());
    put(table, "robux", false, sales.robux.into());
    match purchases.experience {
        Some(id) => put(table, "experience", false, (id as i64).into()),
        None => drop(table.remove("experience")),
    }
    // Said only where it is not so, or was said before.
    if !purchases.sells_alone || table.contains_key("standalone") {
        put(table, "standalone", false, purchases.sells_alone.into());
    }
    put_ids(table, "skipped-products", &purchases.skipped_products);
    put_ids(table, "skipped-passes", &purchases.skipped_passes);
    let skipped = purchases.skipped_subscriptions.iter();
    let skipped: Vec<_> = skipped
        .map(|id| id_text(Goods::Subscription, *id))
        .collect();
    put_texts(table, "skipped-subscriptions", &skipped);
    let premium = sales.premium.map(|id| id_text(Goods::Subscription, id));
    put_text(table, "premium", premium.as_deref());
    for paid in &purchases.through {
        let name = paid.provider().name();
        let fields = || paid.provider().fields().iter().filter(|f| !f.secret);
        if !table.contains_key(name) && !fields().any(|f| paid.settings.contains_key(f.key)) {
            continue;
        }
        let own = table.entry(name).or_insert_with(toml_edit::table);
        if let Some(own) = own.as_table_like_mut() {
            for field in fields() {
                let given = paid.settings.get(field.key);
                put_text(own, field.key, given.map(String::as_str));
            }
        }
    }
    relay::write(table, &purchases.relay);
    for goods in Goods::ALL {
        write_sales(table, goods, sales.items(goods), &sales.currency);
    }
}

/// Writes a list of texts, which is left as it is laid out if it says the same.
fn put_texts(table: &mut dyn TableLike, field: &str, texts: &[String]) {
    let old = table.get(field).and_then(Item::as_array);
    let is_so = old.is_some_and(|old| {
        let old = old.iter().map(|text| text.as_str().unwrap_or_default());
        old.eq(texts.iter().map(String::as_str))
    });
    if texts.is_empty() {
        table.remove(field);
    } else if !is_so {
        let list: Array = texts.iter().map(String::as_str).collect();
        put(table, field, false, list.into());
    }
}

/// Names the providers as the file did: one alone as `provider`, unless it has a list.
fn write_chosen(table: &mut dyn TableLike, through: &[Paid]) {
    if let ([one], false) = (through, table.contains_key("providers")) {
        return put(table, "provider", false, one.provider().name().into());
    }
    table.remove("provider");
    let names: Vec<_> = through.iter().map(|paid| paid.provider().name()).collect();
    let old = table.get("providers").and_then(Item::as_array);
    let is_so = old.is_some_and(|old| {
        let old = old.iter().map(|name| name.as_str().unwrap_or_default());
        old.eq(names.iter().copied())
    });
    // One that has not changed is left as it is laid out.
    if !is_so {
        let list: Array = names.into_iter().collect();
        put(table, "providers", false, list.into());
    }
}

/// Whether the text is an amount above nothing in the currency.
fn is_price(text: &str, currency: &str) -> bool {
    Money::parse(text, currency).is_some_and(|money| money.parts > 0)
}

fn write_sales(table: &mut dyn TableLike, goods: Goods, sales: &[Sale], currency: &str) {
    let list = list_of(goods);
    if sales.is_empty() {
        table.remove(list);
        return;
    }
    let array = table
        .entry(list)
        .or_insert_with(|| Item::ArrayOfTables(ArrayOfTables::new()));
    let Some(array) = array.as_array_of_tables_mut() else {
        return;
    };
    let id_of = |one: &Table| {
        let id = one.get("id")?;
        match goods {
            Goods::Subscription => subscription_id(id.as_str()?),
            _ => u64::try_from(id.as_integer()?).ok(),
        }
    };
    // One still sold keeps the comments in it.
    array.retain(|one| sales.iter().any(|sale| id_of(one) == Some(sale.id)));
    for sale in sales {
        let at = array.iter().position(|one| id_of(one) == Some(sale.id));
        let at = at.unwrap_or_else(|| {
            array.push(Table::new());
            array.len() - 1
        });
        let Some(one) = array.get_mut(at) else {
            continue;
        };
        let id = match goods {
            Goods::Subscription => id_text(goods, sale.id).into(),
            _ => (sale.id as i64).into(),
        };
        put(one, "id", false, id);
        let some = |text: &'_ str| (!text.is_empty()).then(|| text.to_owned());
        put_text(one, "name", some(&sale.name).as_deref());
        put_text(one, "description", some(&sale.description).as_deref());
        match sale.robux {
            Some(robux) => put(one, "robux", false, (robux as i64).into()),
            None => drop(one.remove("robux")),
        }
        // A price that says the same is left as it is written.
        let money = sale.money.as_ref().filter(|text| is_price(text, currency));
        if one.get(PRICE.0).and_then(amount).as_ref() != money {
            put_text(one, PRICE.0, money.map(String::as_str));
        }
        match sale.icon {
            Some(icon) => put(one, "icon", false, (icon as i64).into()),
            None => drop(one.remove("icon")),
        }
        if sale.fetched {
            put(one, "fetched", false, true.into());
        } else {
            one.remove("fetched");
        }
    }
}
