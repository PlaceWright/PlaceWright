//! What a place's scripts do with purchases: whether the game sells anything, and the ids
//! of the developer products, game passes and subscriptions it names. The scripts are read
//! once, for this and for the assets, and values are followed by the same [`Follower`].

use std::collections::{BTreeMap, BTreeSet, HashSet};

use placewright_core::{InstanceId, Value};
use placewright_payments::{env_var, Use, DEFAULT_PROVIDER};
use placewright_roles::Goods;

use crate::asset_refs::ids;
use crate::place_ids::check_id;
use crate::project::{id_text, list_of, subscription_id, Project, Purchases, Standing};
use crate::report::PlaceReport;
use crate::scripts::follow::{At, Follower, Origin, Seen, Val, Why};
use crate::scripts::luau::{Node, Source, Tree};
use crate::scripts::words_of;

const SERVICE: &str = "MarketplaceService";

/// The methods that sell, or ask what was sold, each with the place of the id it takes and
/// what that is of, for those a game can sell here. No other class has one of these names.
const CALLS: [(&str, Option<(usize, Goods)>); 20] = [
    ("PromptProductPurchase", Some((1, Goods::Product))),
    ("PromptGamePassPurchase", Some((1, Goods::Pass))),
    ("UserOwnsGamePassAsync", Some((1, Goods::Pass))),
    ("PlayerOwnsAsset", None),
    ("PlayerOwnsAssetAsync", None),
    ("PlayerOwnsBundle", None),
    ("PlayerOwnsBundleAsync", None),
    ("PromptBundlePurchase", None),
    ("PromptBulkPurchase", None),
    ("PromptPremiumPurchase", None),
    ("PromptRobloxSubscriptionPurchase", None),
    ("GetRobloxSubscriptionDetailsAsync", None),
    ("PromptSubscriptionPurchase", Some((1, Goods::Subscription))),
    ("PromptCancelSubscription", Some((1, Goods::Subscription))),
    (
        "GetUserSubscriptionStatusAsync",
        Some((1, Goods::Subscription)),
    ),
    (
        "GetUserSubscriptionDetailsAsync",
        Some((1, Goods::Subscription)),
    ),
    (
        "GetUserSubscriptionPaymentHistoryAsync",
        Some((1, Goods::Subscription)),
    ),
    (
        "GetSubscriptionProductInfoAsync",
        Some((0, Goods::Subscription)),
    ),
    ("GetDeveloperProductsAsync", None),
    ("BindReceiptHandler", None),
];

/// Those that offer Roblox Premium, for which a game may name a subscription of its own.
const PREMIUM: [&str; 2] = ["PromptPremiumPurchase", "PromptRobloxSubscriptionPurchase"];

/// A method that sells too, but whose name a game's own code may well use.
const COMMON: &str = "PromptPurchase";

/// What a script sets or listens to that sells.
const MEMBERS: [&str; 8] = [
    "ProcessReceipt",
    "PromptProductPurchaseFinished",
    "PromptGamePassPurchaseFinished",
    "PromptPurchaseFinished",
    "PromptSubscriptionPurchaseFinished",
    "PromptPremiumPurchaseFinished",
    "PromptRobloxSubscriptionPurchaseFinished",
    "UserSubscriptionStatusChanged",
];

const DETAILS: [&str; 2] = ["GetProductInfo", "GetProductInfoAsync"];

/// The field of a receipt that says which product was bought.
const BOUGHT: &str = "ProductId";

/// The smallest number that is taken for an id by its name alone.
const LEAST_NAMED: u64 = 1_000_000;

/// The ids of one kind, each with where it is used or kept, as `Full.Name:line`.
pub type Ids = BTreeMap<u64, Vec<String>>;

/// What a place's scripts say of purchases.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Evidence {
    /// Each use, as `Full.Name:line: PromptProductPurchase`.
    pub uses: Vec<String>,
    pub products: Ids,
    pub passes: Ids,
    pub subscriptions: Ids,
    /// The uses whose id, or some of whose ids, cannot be told from the source.
    pub untold: Vec<String>,
}

impl Evidence {
    /// Whether the place sells anything.
    pub fn sells(&self) -> bool {
        !self.uses.is_empty()
    }

    /// Whether it offers Roblox Premium.
    pub fn offers_premium(&self) -> bool {
        let mut uses = self.uses.iter();
        uses.any(|used| PREMIUM.iter().any(|name| used.ends_with(name)))
    }

    pub fn ids(&self, goods: Goods) -> &Ids {
        match goods {
            Goods::Product => &self.products,
            Goods::Pass => &self.passes,
            Goods::Subscription => &self.subscriptions,
        }
    }

    fn ids_mut(&mut self, goods: Goods) -> &mut Ids {
        match goods {
            Goods::Product => &mut self.products,
            Goods::Pass => &mut self.passes,
            Goods::Subscription => &mut self.subscriptions,
        }
    }

    fn note(&mut self, goods: Goods, id: u64, at: String) {
        let places = self.ids_mut(goods).entry(id).or_default();
        if !places.contains(&at) {
            places.push(at);
        }
    }
}

/// What all of a project's places say together.
pub fn of_project(reports: &[PlaceReport]) -> Evidence {
    let mut all = Evidence::default();
    for report in reports {
        let one = &report.purchases;
        all.uses.extend(one.uses.iter().cloned());
        all.untold.extend(one.untold.iter().cloned());
        for goods in Goods::ALL {
            for (id, places) in one.ids(goods) {
                for at in places {
                    all.note(goods, *id, at.clone());
                }
            }
        }
    }
    all
}

/// Puts each id the scripts name on the project's list, with nothing yet known of it but
/// for what the list says already. One the developer took off stays off. Says whether the
/// list changed.
pub fn list(purchases: &mut Purchases, found: &Evidence) -> bool {
    let mut changed = false;
    for goods in Goods::ALL {
        let ids = found.ids(goods);
        for &id in ids.keys() {
            let known = purchases.items(goods).iter().any(|item| item.id == id);
            if known || purchases.skipped(goods).contains(&id) {
                continue;
            }
            let new = placewright_payments::Item {
                id,
                ..Default::default()
            };
            purchases.items_mut(goods).push(new);
            changed = true;
        }
    }
    changed
}

/// Where nobody can subscribe to what the scripts offer, and a Roblox Premium that nothing
/// stands for.
pub fn unsubscribed(project: &Project, found: &Evidence) -> Vec<String> {
    let purchases = &project.purchases;
    let mut selling = project.outputs;
    selling.standalone &= purchases.sells_alone;
    let mut missing = Vec::new();
    if !found.subscriptions.is_empty() || purchases.sales.premium.is_some() {
        for how in selling.uses() {
            let platforms = selling.platforms().into_iter();
            for platform in platforms.filter(|on| selling.uses_on(&[*on]).contains(&how)) {
                let by = purchases.serving(platform);
                if by.is_none_or(|by| by.subscribes(how)) {
                    continue;
                }
                let alone = match how {
                    Use::Hosted => "",
                    Use::Alone => "in the single-player game ",
                };
                let on = platform.words();
                let why = format!(
                    "nobody can subscribe {alone}{on}: players who are asked to are told so"
                );
                if !missing.contains(&why) {
                    missing.push(why);
                }
            }
        }
    }
    if found.offers_premium() && purchases.sales.premium.is_none() {
        missing.push(
            "the scripts offer Roblox Premium, which nobody can have here until one of the \
             game's subscriptions stands for it: premium = \"EXP-11111111\" in [purchases]"
                .to_owned(),
        );
    }
    missing
}

/// What a game that sells still needs before its players can buy, each as a sentence:
/// nothing for a game that sells nothing.
pub fn missing(project: &Project, found: &Evidence) -> Vec<String> {
    if !found.sells() {
        return Vec::new();
    }
    let purchases = &project.purchases;
    let mut missing = Vec::new();
    let uses = purchases.sells_in(project.outputs.uses());
    let mut selling = project.outputs;
    selling.standalone &= purchases.sells_alone;
    let each = purchases.through();
    let fields = each.iter().flat_map(|paid| {
        // What the game played alone needs otherwise is its relay, which had the rest when it
        // was made.
        let mut needs = purchases.uses_of(paid.provider(), &project.outputs);
        needs.retain(|how| *how == Use::Hosted || paid.sells_by_device());
        let fields = paid.missing_fields(&needs).into_iter();
        fields.map(|field| (paid.provider(), field))
    });
    for (provider, field) in fields {
        missing.push(if field.secret {
            format!(
                "nothing can be bought until the {} is given, in the wizard or as {}",
                field.label,
                env_var(provider, field)
            )
        } else {
            format!(
                "nothing can be bought until [purchases.{}] has {} = \"{}\"",
                provider.name(),
                field.key,
                field.hint
            )
        });
    }
    for paid in each {
        let refused = uses
            .iter()
            .filter_map(|how| paid.provider().serves(*how).err());
        missing.extend(refused.map(|why| why.trim_end_matches('.').to_owned()));
    }
    for platform in selling.platforms() {
        if purchases.serving(platform).is_none() {
            let titles: Vec<_> = each.iter().map(|paid| paid.provider().title()).collect();
            missing.push(format!(
                "nothing can be bought {}, where {} does not sell: add a provider that does, as \
                 {DEFAULT_PROVIDER}, in [purchases]",
                platform.words(),
                titles.join(" or ")
            ));
        }
    }
    // The relay serves the game played alone where the provider it is of sells.
    let relayed = purchases.relayed().is_some_and(|paid| {
        let uses = purchases.uses_of(paid.provider(), &project.outputs);
        uses.contains(&Use::Alone)
    });
    if relayed {
        missing.extend(match purchases.relay_stands(project.game_id) {
            Standing::None => Some(
                "nothing can be bought in the single-player game: its relay is not deployed. \
                 Deploy it in the wizard's Purchases step, or say standalone = false in \
                 [purchases] to sell nothing there"
                    .to_owned(),
            ),
            Standing::OutOfDate => Some(
                "the single-player game's relay has older items or prices than this project, or is \
                 of an older PlaceWright: one from before subscriptions sells none. Deploy it again, in the wizard's Purchases step"
                    .to_owned(),
            ),
            Standing::Current => None,
        });
    }
    missing.extend(unsubscribed(project, found));
    for (goods, what) in [
        (Goods::Product, "product"),
        (Goods::Pass, "game pass"),
        (Goods::Subscription, "subscription"),
    ] {
        let (items, list) = (purchases.items(goods), list_of(goods));
        for id in found.ids(goods).keys() {
            if purchases.skipped(goods).contains(id) {
                continue;
            }
            let item = items.iter().find(|item| item.id == *id);
            // One fetched with no price is not for sale on Roblox either, but for a subscription
            // in real money, whose price Roblox does not give.
            let is_told =
                |item: &placewright_payments::Item| item.fetched && goods != Goods::Subscription;
            if item.is_none_or(|item| item.price(&purchases.sales).is_none() && !is_told(item)) {
                let id = id_text(goods, *id);
                missing.push(format!(
                    "the {what} {id} has no price, so it is not for sale: give it one in \
                     [[purchases.{list}]]"
                ));
            }
        }
    }
    missing
}

/// What a place's scripts say. `all` is every instance of the place.
pub(crate) fn scan(follow: &mut Follower<'_>, all: &[InstanceId]) -> Evidence {
    let mut scanner = Scanner {
        follow,
        found: Evidence::default(),
        used: HashSet::new(),
    };
    scanner.uses();
    if scanner.found.sells() {
        scanner.receipts();
        scanner.named(all);
    }
    let mut found = scanner.found;
    let mut seen = BTreeSet::new();
    found.uses.retain(|used| seen.insert(used.clone()));
    found
}

struct Scanner<'f, 't> {
    follow: &'f mut Follower<'t>,
    found: Evidence,
    /// Where the numbers taken are written.
    used: HashSet<Origin>,
}

impl Scanner<'_, '_> {
    fn line(&self, at: At) -> String {
        let script = &self.follow.scripts[at.script];
        format!("{}:{}", script.name, self.follow.line(at))
    }

    fn each_expr(&self) -> Vec<At> {
        let scripts = self.follow.scripts.iter().enumerate();
        scripts
            .flat_map(|(script, s)| (0..s.tree.exprs.len()).map(move |expr| At { script, expr }))
            .collect()
    }

    fn uses(&mut self) {
        for at in self.each_expr() {
            self.look(at);
        }
        for (script, one) in self.follow.scripts.iter().enumerate() {
            for set in &one.tree.sets {
                let key = set
                    .key
                    .filter(|key| one.tree.text(*key) == Some(MEMBERS[0]));
                if let Some(expr) = key {
                    let line = self.line(At { script, expr });
                    self.found.uses.push(format!("{line}: {}", MEMBERS[0]));
                }
            }
        }
    }

    fn look(&mut self, at: At) {
        let tree = self.follow.tree(at);
        let line = self.line(at);
        if let Node::Index(_, key) = tree.node(at.expr) {
            let key = tree.text(*key);
            if let Some(name) = MEMBERS.into_iter().find(|name| key == Some(name)) {
                self.found.uses.push(format!("{line}: {name}"));
            }
        }
        let Some((on, name, args)) = called(self.follow, at) else {
            return;
        };
        let mut takes = None;
        if let Some((_, id)) = CALLS.into_iter().find(|(call, _)| *call == name) {
            takes = id;
        } else if DETAILS.contains(&name) {
            // Of an asset, which is what it asks of when it is not told, nothing is sold.
            let of = args.get(1).and_then(|of| info_type(self.follow, *of));
            takes = Some(match of {
                Some("Product") => (0, Goods::Product),
                Some("GamePass") => (0, Goods::Pass),
                _ => return,
            });
        } else if name != COMMON
            || !is_service(self.follow, on, SERVICE, &["marketplace", "market"])
        {
            return;
        }
        let used = format!("{line}: {name}");
        if let Some((place, goods)) = takes {
            let seen = args.get(place).map(|id| self.follow.follow(*id, &None));
            let any = seen
                .as_ref()
                .is_some_and(|seen| self.take(goods, seen, &line));
            if !any || seen.is_some_and(|seen| !seen.why.is_empty()) {
                self.found.untold.push(used.clone());
            }
        }
        self.found.uses.push(used);
    }

    /// Notes each number a value can be as an id. Whether any is one.
    fn take(&mut self, goods: Goods, seen: &Seen, line: &str) -> bool {
        let mut any = false;
        for val in &seen.vals {
            let (origin, id) = match val {
                Val::Number { origin, text, .. } => (Some(origin.clone()), check_id(text).ok()),
                Val::Text(text, at) => (at.map(Origin::Script), subscription_id(text)),
                _ => continue,
            };
            // A number is never a subscription's, and nothing else has its form.
            let fits = matches!(val, Val::Text(..)) == (goods == Goods::Subscription);
            if let Some(id) = id.filter(|_| fits) {
                self.used.extend(origin);
                self.found.note(goods, id, line.to_owned());
                any = true;
            }
        }
        any
    }

    /// The ids a receipt's product is compared with, or looked up by in a table:
    /// `receipt.ProductId == 71` and `handlers[receipt.ProductId]`.
    fn receipts(&mut self) {
        for at in self.each_expr() {
            let of = |expr| At { expr, ..at };
            let tree = self.follow.tree(at);
            let line = self.line(at);
            match tree.node(at.expr) {
                Node::Equal(parts) if parts.iter().any(|&part| is_bought(tree, part)) => {
                    for &part in parts.iter().filter(|&&part| !is_bought(tree, part)) {
                        let seen = self.follow.follow(of(part), &None);
                        self.take(Goods::Product, &seen, &line);
                    }
                }
                Node::Index(base, key) if is_bought(tree, *key) => {
                    let tables = self.follow.follow(of(*base), &None);
                    for table in tables.tables().collect::<Vec<_>>() {
                        for (key, _) in self.follow.entries(table) {
                            if let Some(key) = key {
                                let seen = self.follow.follow(key, &None);
                                self.take(Goods::Product, &seen, &line);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// The ids of subscriptions in scripts, attributes and value objects, which nothing else
    /// looks like, and the long numbers in scripts, attributes and value objects whose names say they are
    /// a product's or a pass's id, and that nothing found so far uses: one a client sends
    /// to the server, say, cannot be followed.
    fn named(&mut self, all: &[InstanceId]) {
        for at in self.each_expr() {
            let text = match self.follow.node(at) {
                Node::Number(number) => ids::without_marks(number),
                Node::Text(text) => (*text).to_owned(),
                _ => continue,
            };
            let mut names = self.follow.names_to(at);
            names.reverse();
            let line = self.line(at);
            self.name(Origin::Script(at), &names, &text, line);
        }
        let model = self.follow.model;
        let mut kept = Vec::new();
        for (name, held) in &self.follow.attributes {
            for (id, value) in held {
                kept.push((*id, Some(name.clone()), value.clone()));
            }
        }
        for &id in all {
            if model.is_a(id, "ValueBase").unwrap_or(false) {
                kept.push((id, None, model.get(id, "Value").unwrap_or(Value::Nil)));
            }
        }
        for (id, attribute, value) in kept {
            let text = match value {
                Value::Int(n) => n.to_string(),
                Value::Number(n) => n.to_string(),
                Value::String(text) => text.to_string(),
                _ => continue,
            };
            let name = |id| model.name(id).unwrap_or_default().to_string();
            let field = attribute.as_deref().unwrap_or("Value");
            let at = format!("{}.{field}", model.full_name(id).unwrap_or_default());
            let mut names: Vec<String> = attribute.iter().cloned().collect();
            names.push(name(id));
            names.extend(model.parent(id).ok().flatten().map(name));
            let origin = Origin::Object(id, attribute.as_deref().map(Into::into));
            self.name(origin, &names, &text, at);
        }
    }

    /// Notes a number if its names, the nearest first, say it is an id.
    fn name(&mut self, origin: Origin, names: &[String], text: &str, at: String) {
        if let Some(id) = subscription_id(text) {
            if !self.used.contains(&origin) {
                self.found.note(Goods::Subscription, id, at);
            }
            return;
        }
        let Some(id) = check_id(text).ok().filter(|&id| id >= LEAST_NAMED) else {
            return;
        };
        if self.used.contains(&origin) {
            return;
        }
        if let Some(goods) = goods_of(names) {
            self.found.note(goods, id, at);
        }
    }
}

/// What the names a number is kept under, the nearest first, say it is the id of: its own
/// name says so, as `CoinsProductId`, or says it is an id or nothing, in what is named for
/// products or passes.
fn goods_of(names: &[String]) -> Option<Goods> {
    let says = |name: &String| {
        words_of(name).iter().find_map(|word| match word.as_str() {
            "product" | "devproduct" | "productid" => Some(Goods::Product),
            // `words_of` takes the `s` alone from the end of `Passes`.
            "pass" | "passe" | "gamepass" | "gamepasse" | "passid" | "gamepassid" => {
                Some(Goods::Pass)
            }
            _ => None,
        })
    };
    let (own, around) = names.split_first()?;
    let words = words_of(own);
    let is_id = words.is_empty() || words == ["id"];
    // `ProductPrice` is not an id, and nor is `PassIcon`.
    let is_own = says(own).filter(|_| {
        let last = words.last().map(String::as_str).unwrap_or_default();
        last.ends_with("id") || last.ends_with("product") || last.ends_with("pass")
    });
    is_own.or_else(|| {
        let direct = around.first().and_then(says);
        let far = around.iter().find_map(says);
        // `Products = { Coins = 71 }`, but not `Product = { Image = 71 }`.
        let other = words.iter().any(|word| NOT_IDS.contains(&word.as_str()));
        match is_id {
            true => far,
            false => direct.filter(|_| !other),
        }
    })
}

/// What a name says a number is when it is not the id of what the name around it says.
const NOT_IDS: [&str; 14] = [
    "image",
    "icon",
    "texture",
    "asset",
    "sound",
    "animation",
    "mesh",
    "price",
    "cost",
    "robux",
    "amount",
    "value",
    "badge",
    "group",
];

/// Whether an expression is a receipt's `ProductId`, or a variable set to one.
fn is_bought(tree: &Tree<'_>, expr: usize) -> bool {
    let field =
        |expr| matches!(tree.node(expr), Node::Index(_, key) if tree.text(*key) == Some(BOUGHT));
    field(expr)
        || match tree.node(expr) {
            Node::Name(bind) => tree.bindings[*bind]
                .sources
                .iter()
                .any(|source| matches!(source, Source::Expr(value) if field(*value))),
            _ => false,
        }
}

/// What is called on what, and with what after `self`: `service:Name(...)`,
/// `service.Name(service, ...)` or `pcall(service.Name, service, ...)`.
fn called<'t>(follow: &Follower<'t>, at: At) -> Option<(At, &'t str, Vec<At>)> {
    let tree = follow.tree(at);
    let of = |expr| At { expr, ..at };
    let all = |args: &[usize]| args.iter().map(|&arg| of(arg)).collect();
    match tree.node(at.expr) {
        Node::Method(on, name, args) => Some((of(*on), *name, all(args))),
        Node::Call(callee, args) => {
            let method = |expr| match tree.node(expr) {
                Node::Index(on, key) => Some((of(*on), tree.text(*key)?)),
                _ => None,
            };
            let known = |name: &str| {
                let sells = CALLS.iter().any(|(call, _)| *call == name);
                sells || name == COMMON || DETAILS.contains(&name)
            };
            if let Some((on, name)) = method(*callee).filter(|(_, name)| known(name)) {
                return Some((on, name, all(args.get(1..)?)));
            }
            // After what is called come `xpcall`'s handler and `self`.
            let skips = 2 + usize::from(tree.builtin(*callee) == Some("xpcall"));
            let first = usize::from(tree.library(*callee) == Some(("task", "delay")));
            let (on, name) = method(*args.get(first)?)?;
            let rest = args.get(first + skips..).unwrap_or_default();
            known(name).then(|| (on, name, all(rest)))
        }
        _ => None,
    }
}

/// The item of `Enum.InfoType` an expression names.
fn info_type<'t>(follow: &Follower<'t>, at: At) -> Option<&'t str> {
    let tree = follow.tree(at);
    let Node::Index(of, item) = tree.node(at.expr) else {
        return None;
    };
    let Node::Index(_, name) = tree.node(*of) else {
        return None;
    };
    (tree.text(*name) == Some("InfoType"))
        .then(|| tree.text(*item))
        .flatten()
}

/// Whether an expression is the service of this class, or is named as it, or with one of
/// `words`, where it cannot be followed.
pub(crate) fn is_service(follow: &mut Follower<'_>, at: At, service: &str, words: &[&str]) -> bool {
    let seen = follow.follow(at, &None);
    let model = follow.model;
    if !seen.vals.is_empty() {
        return seen
            .objects()
            .any(|id| model.class_name(id).as_deref() == Ok(service));
    }
    let named = seen.why.iter().any(|why| {
        matches!(why, Why::NoObject(name) | Why::Property(name) | Why::NoField(name)
            if name == service)
    });
    named || {
        let path = follow.words_of(at);
        let named = words_of(path.rsplit('.').next().unwrap_or_default());
        named.iter().any(|word| words.contains(&word.as_str()))
    }
}
