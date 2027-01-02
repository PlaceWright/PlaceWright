//! `MarketplaceService`: what a game sells to its players, for real money.
//!
//! The server decides everything. A prompt, wherever a script asks for it, is the
//! server's: it says to the player's client what is sold and for how much, and the client
//! says back that the player wants it or does not. What the client says starts a payment
//! and never ends one: an order is written in the game's data store, and is marked paid only
//! once the payment provider, asked by the server, says that it has the money. The server then
//! gives the pass, or has `ProcessReceipt` give the product.
//!
//! Each player pays through the provider that serves the platform they play on. One that
//! serves it by a store of the player's device has no page: the client has the store sell,
//! and hands the server what the store gave it, which the server asks the provider about.
//!
//! The design is in `.claude/docs/design/purchases.md`.

mod client;
mod listing;
mod receipts;
mod server;
mod subscriptions;

use std::rc::Rc;

use mlua::{Lua, MultiValue, Table, Thread, Value as LuaValue};
use placewright_core::word::{Details, Word};
use placewright_core::{InstanceId, Value};
use placewright_roles::{subscription_text, Goods, Platform};

pub use self::client::{ShopKind, ShopPrompt, ShopState};
pub use self::listing::{OwnSubscription, OwnSubscriptions};
pub(crate) use self::receipts::callback_set;
use crate::assets::details::subscription_arg;
use crate::assets::insert::asset_arg;
use crate::remote::session::{is_here, local_player};
use crate::remote::{decides, needs};
use crate::runtime::call::{cannot_cast, fail, Args};
use crate::runtime::services::{nothing, settle, Does, ServiceMethod};
use crate::runtime::signal::fire;
use crate::runtime::{OutputLevel, Runtime, Shared};
use crate::values::{date_time::of_ms as date_time, from_lua, opaque_lua};

pub(crate) const SERVICE: &str = "MarketplaceService";
pub(crate) const PROCESS_RECEIPT: &str = "ProcessReceipt";

/// The callback a script sets, for the list of them.
pub(crate) const CALLBACK: (&str, &str) = (SERVICE, PROCESS_RECEIPT);

pub(crate) const METHODS: &[ServiceMethod] = &[
    (
        SERVICE,
        "PromptProductPurchase",
        Does::Answers(prompt_product),
    ),
    (
        SERVICE,
        "PromptGamePassPurchase",
        Does::Answers(prompt_pass),
    ),
    (SERVICE, "PromptPurchase", Does::Answers(prompt_asset)),
    (
        SERVICE,
        "PromptBundlePurchase",
        Does::Answers(prompt_bundle),
    ),
    (SERVICE, BULK, Does::Answers(prompt_bulk)),
    (
        SERVICE,
        "PromptSubscriptionPurchase",
        Does::Answers(prompt_subscription),
    ),
    (
        SERVICE,
        "PromptCancelSubscription",
        Does::Answers(prompt_cancel),
    ),
    (
        SERVICE,
        "PromptPremiumPurchase",
        Does::Answers(prompt_premium),
    ),
    (
        SERVICE,
        "PromptRobloxSubscriptionPurchase",
        Does::Answers(prompt_premium),
    ),
    (
        SERVICE,
        subscriptions::STATUS,
        Does::Waits(subscriptions::status),
    ),
    (
        SERVICE,
        subscriptions::DETAILS,
        Does::Waits(subscriptions::details),
    ),
    (
        SERVICE,
        subscriptions::HISTORY,
        Does::Waits(subscriptions::history),
    ),
    (
        SERVICE,
        "GetRobloxSubscriptionDetailsAsync",
        Does::Waits(premium_details),
    ),
    (SERVICE, "UserOwnsGamePassAsync", Does::Waits(owns_pass)),
    // What Roblox sells, and nobody can have bought here.
    (SERVICE, "PlayerOwnsAsset", Does::Waits(owns_nothing)),
    (SERVICE, "PlayerOwnsAssetAsync", Does::Waits(owns_nothing)),
    (SERVICE, "PlayerOwnsBundle", Does::Waits(owns_nothing)),
    (SERVICE, "PlayerOwnsBundleAsync", Does::Waits(owns_nothing)),
];

const BULK: &str = "PromptBulkPurchase";

/// The most items of one bulk purchase, as documented.
const MOST_BULK: usize = 20;

/// Of `Enum.PurchaseOption`.
const TIMED: u32 = 1;

/// The signals fired here.
pub(crate) const SIGNALS: [(&str, &[&str]); 1] = [(
    SERVICE,
    &[
        "PromptProductPurchaseFinished",
        "PromptGamePassPurchaseFinished",
        "PromptPurchaseFinished",
        "PromptBundlePurchaseFinished",
        "PromptBulkPurchaseFinished",
        "PromptSubscriptionPurchaseFinished",
        "PromptPremiumPurchaseFinished",
        "PromptRobloxSubscriptionPurchaseFinished",
    ],
)];

/// The kinds of [`Word`] said between the sides.
mod words {
    use placewright_core::word::SHOP;

    /// A client's: a script there prompts its player.
    pub const PROMPT: u8 = SHOP;
    pub const BUY: u8 = SHOP + 1;
    pub const CLOSE: u8 = SHOP + 2;
    pub const OWNS: u8 = SHOP + 3;
    /// What the store of the player's device gave for an order.
    pub const HANDS: u8 = SHOP + 4;
    /// The player left the store of their device with nothing.
    pub const LEFT: u8 = SHOP + 5;
    /// The store of the player's device has finished a purchase.
    pub const FINISHED: u8 = SHOP + 6;
    /// The player would cancel the subscription they are told they have.
    pub const CANCEL: u8 = SHOP + 7;
    /// A script asks whether a player has the subscription that stands for Roblox Premium.
    pub const MEMBER: u8 = SHOP + 8;
    /// The player's own menu asks which subscriptions they have.
    pub const LISTS: u8 = SHOP + 9;
    /// The server's.
    pub const SHOW: u8 = SHOP + 16;
    pub const PAY: u8 = SHOP + 17;
    pub const DONE: u8 = SHOP + 18;
    pub const OWNED: u8 = SHOP + 19;
    /// The payment could not begin.
    pub const FAILED: u8 = SHOP + 20;
    /// The player is to pay in the store of their device.
    pub const STORE: u8 = SHOP + 21;
    /// The store of the player's device is to finish a purchase.
    pub const FINISH: u8 = SHOP + 22;
    /// One of the subscriptions the player has, or that there is none.
    pub const LISTED: u8 = SHOP + 23;

    pub fn is_ours(what: u8) -> bool {
        (SHOP..SHOP + 32).contains(&what)
    }
}

/// What a prompt is for. Assets and bundles are Roblox's to sell: a game that prompts for
/// one is told that it was not bought.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Product,
    Pass,
    Asset,
    Bundle,
    /// Several assets and bundles at once.
    Bulk,
    Subscription,
    /// To have a subscription not renewed.
    Cancel,
    /// Roblox Premium, for which one of the game's subscriptions may stand.
    Premium,
}

impl Kind {
    const ALL: [(Kind, &'static str); 8] = [
        (Kind::Product, "product"),
        (Kind::Pass, "pass"),
        (Kind::Asset, "asset"),
        (Kind::Bundle, "bundle"),
        (Kind::Bulk, "bulk"),
        (Kind::Subscription, "subscription"),
        (Kind::Cancel, "cancel"),
        (Kind::Premium, "premium"),
    ];

    fn text(self) -> &'static str {
        Kind::ALL
            .iter()
            .find(|(kind, _)| *kind == self)
            .map_or("", |(_, text)| text)
    }

    fn read(text: &str) -> Option<Kind> {
        let found = Kind::ALL.iter().find(|(_, known)| *known == text);
        found.map(|(kind, _)| *kind)
    }

    fn goods(self) -> Option<Goods> {
        match self {
            Kind::Product => Some(Goods::Product),
            Kind::Pass => Some(Goods::Pass),
            Kind::Subscription | Kind::Premium => Some(Goods::Subscription),
            _ => None,
        }
    }
}

/// The state of purchases in one runtime.
#[derive(Default)]
pub(crate) struct MarketState {
    subscriptions: subscriptions::SubscriptionState,
    server: server::ServerState,
    client: client::ClientState,
    listing: listing::ListingState,
}

fn word<const N: usize>(what: u8, texts: [String; N], numbers: Vec<f32>) -> Word {
    let texts = texts.to_vec();
    Word {
        what,
        about: None,
        details: Details { numbers, texts },
    }
}

/// Says something to the other side of a player.
fn say(shared: &Shared, player: InstanceId, word: Word) {
    placewright_core::word::say(&shared.model.borrow(), player, word);
}

/// The host's menu has opened over a client's game: what it lists is asked for anew.
pub(crate) fn menu_opened(shared: &Shared) {
    listing::want(shared);
}

/// Says what the client of a player who is joining runs on.
pub(crate) fn set_platform(shared: &Shared, player: InstanceId, platform: Platform) {
    shared.market.server.set_platform(player, platform);
}

/// How a prompt ended.
#[derive(Clone, Copy, Debug)]
struct End<'a> {
    kind: Kind,
    id: i64,
    bought: bool,
    /// Whether the player asked to buy it.
    tried: bool,
    /// The items of a bulk purchase, as [`bulk_text`] writes them.
    items: &'a str,
}

/// Tells the scripts here how a prompt ended.
fn finished(shared: &Shared, player: InstanceId, end: End) {
    let End {
        kind,
        id,
        bought,
        tried,
        items,
    } = end;
    let Ok(service) = shared.model.borrow_mut().create_service(SERVICE) else {
        return;
    };
    let user = shared.model.borrow().read(player).whole("UserId", 0);
    let whom = Value::Instance(Some(player));
    let (signal, who) = match kind {
        Kind::Cancel => return,
        Kind::Subscription => {
            let args = [
                whom,
                Value::string(subscription_text(id)),
                Value::Bool(tried),
            ];
            let signal = "PromptSubscriptionPurchaseFinished";
            return fire(shared, service, signal, &args);
        }
        Kind::Premium => {
            fire(shared, service, "PromptPremiumPurchaseFinished", &[]);
            let args = [whom, Value::Bool(tried)];
            let signal = "PromptRobloxSubscriptionPurchaseFinished";
            return fire(shared, service, signal, &args);
        }
        Kind::Bulk => {
            let results = shared.lua.try_upgrade();
            let results = results.and_then(|lua| bulk_results(shared, &lua, items).ok());
            let args = [
                whom,
                Value::enum_item("MarketplaceBulkPurchasePromptStatus", ABORTED),
                results.unwrap_or(Value::Nil),
            ];
            return fire(shared, service, "PromptBulkPurchaseFinished", &args);
        }
        Kind::Product => ("PromptProductPurchaseFinished", Value::Int(user)),
        Kind::Pass => (
            "PromptGamePassPurchaseFinished",
            Value::Instance(Some(player)),
        ),
        Kind::Asset => ("PromptPurchaseFinished", Value::Instance(Some(player))),
        Kind::Bundle => (
            "PromptBundlePurchaseFinished",
            Value::Instance(Some(player)),
        ),
    };
    fire(
        shared,
        service,
        signal,
        &[who, Value::Int(id), Value::Bool(bought)],
    );
}

/// Of `Enum.MarketplaceBulkPurchasePromptStatus`, and of `Enum.MarketplaceItemPurchaseStatus`.
const ABORTED: u32 = 2;
const NOT_FOR_SALE: u32 = 7;

/// What came of each item of a bulk purchase: none is ever sold.
fn bulk_results(shared: &Shared, lua: &Lua, items: &str) -> mlua::Result<Value> {
    let list = lua.create_table()?;
    for item in items.split(',').filter(|item| !item.is_empty()) {
        let (of, id) = item.split_once(':').unwrap_or_default();
        let one = lua.create_table()?;
        let of = Value::enum_item("MarketplaceProductType", of.parse().unwrap_or(0));
        one.raw_set("type", shared.to_lua(lua, &of)?)?;
        one.raw_set("id", id)?;
        let status = Value::enum_item("MarketplaceItemPurchaseStatus", NOT_FOR_SALE);
        one.raw_set("status", shared.to_lua(lua, &status)?)?;
        list.raw_push(one)?;
    }
    let results = lua.create_table()?;
    results.raw_set("RobuxSpent", 0)?;
    results.raw_set("Items", list)?;
    Ok(opaque_lua(LuaValue::Table(results)))
}

// ----- Methods -----

/// The player a method is given first.
fn player_arg(shared: &Shared, args: &Args) -> mlua::Result<InstanceId> {
    let player = args.optional_instance(1)?.filter(|player| {
        let model = shared.model.borrow();
        model.is_a(*player, "Player") == Ok(true)
    });
    player.map_or_else(|| args.bad(1, "Player"), Ok)
}

fn prompt(shared: &Rc<Shared>, args: &Args, kind: Kind) -> mlua::Result<MultiValue> {
    let player = player_arg(shared, args)?;
    let id = match kind {
        Kind::Subscription | Kind::Cancel => subscription_arg(args, 2)?,
        // Which one it is, is the server's to say.
        Kind::Premium => 0,
        _ => asset_arg(args, 2)?,
    };
    if !is_here(shared, player) {
        return nothing();
    }
    if decides(shared) {
        server::prompt(shared, player, kind, id, "");
    } else if local_player(shared) == Some(player) {
        let texts = [kind.text().to_owned(), id.to_string()];
        say(shared, player, word(words::PROMPT, texts, Vec::new()));
    } else {
        let why = "a client may prompt its own player alone to buy something";
        shared.emit(OutputLevel::Warn, why);
    }
    nothing()
}

fn prompt_product(_: &Lua, s: &Rc<Shared>, _: InstanceId, a: &Args) -> mlua::Result<MultiValue> {
    prompt(s, a, Kind::Product)
}

fn prompt_pass(_: &Lua, s: &Rc<Shared>, _: InstanceId, a: &Args) -> mlua::Result<MultiValue> {
    prompt(s, a, Kind::Pass)
}

fn prompt_asset(_: &Lua, s: &Rc<Shared>, _: InstanceId, a: &Args) -> mlua::Result<MultiValue> {
    prompt(s, a, Kind::Asset)
}

fn prompt_bundle(_: &Lua, s: &Rc<Shared>, _: InstanceId, a: &Args) -> mlua::Result<MultiValue> {
    prompt(s, a, Kind::Bundle)
}

fn prompt_subscription(
    _: &Lua,
    s: &Rc<Shared>,
    _: InstanceId,
    a: &Args,
) -> mlua::Result<MultiValue> {
    prompt(s, a, Kind::Subscription)
}

fn prompt_cancel(_: &Lua, s: &Rc<Shared>, _: InstanceId, a: &Args) -> mlua::Result<MultiValue> {
    prompt(s, a, Kind::Cancel)
}

fn prompt_premium(_: &Lua, s: &Rc<Shared>, _: InstanceId, a: &Args) -> mlua::Result<MultiValue> {
    prompt(s, a, Kind::Premium)
}

/// The items of a bulk purchase as they are carried: `1:16630147,2:182`.
fn bulk_text(given: &LuaValue) -> mlua::Result<String> {
    let LuaValue::Table(list) = given else {
        return cannot_cast(given, "Array");
    };
    let mut items = Vec::new();
    for item in list.sequence_values::<LuaValue>() {
        let item = item?;
        let LuaValue::Table(item) = &item else {
            return cannot_cast(&item, "Dictionary");
        };
        let of: LuaValue = item.raw_get("Type")?;
        let of = match from_lua(&of) {
            Ok(Value::Enum(of)) if &*of.enum_name == "MarketplaceProductType" => of.value,
            _ => return cannot_cast(&of, "MarketplaceProductType"),
        };
        let given: LuaValue = item.raw_get("Id")?;
        let id = match &given {
            LuaValue::String(id) => id.to_string_lossy(),
            LuaValue::Integer(id) => id.to_string(),
            LuaValue::Number(id) => (*id as i64).to_string(),
            _ => return cannot_cast(&given, "string"),
        };
        if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
            return fail(format!("{id} is not the id of an asset or a bundle"));
        }
        if let Some(options) = item.raw_get::<Option<Table>>("PurchaseOptions")? {
            if options.raw_len() > 1 {
                return fail("PurchaseOptions takes one option for each item");
            }
            for option in options.sequence_values::<Table>() {
                let of: LuaValue = option?.raw_get("Type")?;
                let is_timed = match from_lua(&of) {
                    Ok(Value::Enum(of)) => of.value == TIMED,
                    _ => return cannot_cast(&of, "PurchaseOption"),
                };
                if is_timed {
                    return fail("PurchaseOption.TimedOption is no longer accepted");
                }
            }
        }
        items.push(format!("{of}:{id}"));
    }
    if items.len() > MOST_BULK {
        return fail(format!("at most {MOST_BULK} items may be bought at once"));
    }
    Ok(items.join(","))
}

/// What is sold at once like this is Roblox's: nothing of it is for sale.
fn prompt_bulk(
    _: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    needs(decides(shared), BULK, "server")?;
    let player = player_arg(shared, args)?;
    let items = bulk_text(args.get(2))?;
    if is_here(shared, player) {
        server::prompt(shared, player, Kind::Bulk, 0, &items);
    }
    nothing()
}

/// Whether a player has the subscription that stands for Roblox Premium, and since when.
fn premium_details(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let player = player_arg(shared, args)?;
    if !decides(shared) {
        return client::ask_member(shared, player, thread);
    }
    subscriptions::member(shared, lua, player, move |shared, lua, since| {
        let told = since.and_then(|since| member_table(shared, lua, since));
        settle(shared, lua, thread, told.map(|told| vec![told]));
    });
    Ok(())
}

/// The answer of `GetRobloxSubscriptionDetailsAsync`. Whoever is a member subscribed in this
/// game: there is no other way to be one.
fn member_table(shared: &Shared, lua: &Lua, since_ms: Option<u64>) -> mlua::Result<LuaValue> {
    let told = lua.create_table()?;
    told.raw_set("IsSubscribed", since_ms.is_some())?;
    told.raw_set("IsOriginExperience", since_ms.is_some())?;
    if let Some(since) = since_ms {
        told.raw_set("StartTime", shared.to_lua(lua, &date_time(since))?)?;
    }
    Ok(LuaValue::Table(told))
}

fn owns_nothing(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    _: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    settle(shared, lua, thread, Ok(vec![LuaValue::Boolean(false)]));
    Ok(())
}

fn owns_pass(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let user = asset_arg(args, 1)?;
    let pass = asset_arg(args, 2)?;
    if !decides(shared) {
        return client::ask_owns(shared, user, pass, thread);
    }
    let then = move |shared: &Rc<Shared>, lua: &Lua, owns: Result<bool, String>| {
        let answer = owns.or_else(fail).map(|owns| vec![LuaValue::Boolean(owns)]);
        settle(shared, lua, thread, answer);
    };
    server::owns(shared, lua, user, pass, then);
    Ok(())
}

/// What a step does: hears the other side, looks at the orders and gives what was paid.
pub(crate) fn step(shared: &Rc<Shared>, lua: &Lua) {
    let heard = {
        let model = shared.model.borrow();
        placewright_core::word::take_heard(&model, words::is_ours)
    };
    if decides(shared) {
        for (from, word) in heard {
            if let Some(player) = from {
                server::hear(shared, lua, player, &word);
            }
        }
        server::step(shared, lua);
    } else {
        for (_, word) in heard {
            client::hear(shared, lua, &word);
        }
        client::step(shared);
    }
}

impl Runtime {
    /// Gives a game server's runtime its way to the payment providers the game chose. A
    /// runtime given none, or no [stores](Self::set_stores), sells nothing, and says so to a
    /// player who is prompted.
    pub fn set_checkout(&self, checkout: Box<dyn placewright_roles::Checkout>) {
        self.shared.market.server.set_checkout(checkout);
    }
}
