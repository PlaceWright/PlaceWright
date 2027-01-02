//! What a game's own pack says of its assets, its bundles, its places and what it sells, for the calls
//! of `MarketplaceService` and `AssetService` that ask the platform on Roblox. It is one
//! list, which `placewright_native::details` writes, and both sides have it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mlua::{Lua, Table, Thread, Value as LuaValue};
use placewright_core::value::asset::asset_id;
use placewright_core::{InstanceId, Value};
use placewright_roles::{subscription_number, Goods, Money};

use super::insert::asset_arg;
use crate::remote::{has_a_player, needs};
use crate::runtime::call::{cannot_cast, fail, Args};
use crate::runtime::services::{settle, Does, ServiceMethod};
use crate::runtime::{Runtime, Shared};
use crate::stores::pages::{show, Page, Target};
use crate::values::{from_lua, json};

pub(super) const ASSETS: &str = "AssetService";
const MARKET: &str = "MarketplaceService";
const SUBSCRIPTION_INFO: &str = "GetSubscriptionProductInfoAsync";

pub(super) const METHODS: &[ServiceMethod] = &[
    (MARKET, "GetProductInfo", Does::Waits(product_info)),
    (MARKET, "GetProductInfoAsync", Does::Waits(product_info)),
    (
        MARKET,
        "GetDeveloperProductsAsync",
        Does::Waits(developer_products),
    ),
    (MARKET, SUBSCRIPTION_INFO, Does::Waits(subscription_info)),
    (ASSETS, "GetBundleDetailsAsync", Does::Waits(bundle)),
    (ASSETS, "GetAssetIdsForPackage", Does::Waits(package)),
    (ASSETS, "GetAssetIdsForPackageAsync", Does::Waits(package)),
    (ASSETS, "GetGamePlacesAsync", Does::Waits(places)),
    (ASSETS, "GetAudioMetadataAsync", Does::Waits(audio)),
    (ASSETS, "GetCreatorAssetID", Does::Waits(creator)),
    (ASSETS, "SearchAudio", Does::Waits(search_audio)),
    (ASSETS, "SearchAudioAsync", Does::Waits(search_audio)),
    (ASSETS, "CreatePlaceAsync", Does::Waits(not_here)),
    (
        ASSETS,
        "CreatePlaceInPlayerInventoryAsync",
        Does::Waits(not_here),
    ),
    (ASSETS, "SavePlaceAsync", Does::Waits(not_here)),
    (
        ASSETS,
        "PromptImportAnimationClipFromVideoAsync",
        Does::Waits(not_here),
    ),
];

/// The most sounds `GetAudioMetadataAsync` takes at once, as documented.
const MOST_SOUNDS: usize = 30;

/// The items of `Enum.InfoType` a pack answers for.
const INFO_ASSET: u32 = 0;
const INFO_PRODUCT: u32 = 1;
const INFO_PASS: u32 = 2;
const INFO_BUNDLE: u32 = 4;

/// The items of `Enum.AudioSubType`.
const MUSIC: u32 = 1;
const SOUND_EFFECT: u32 = 2;

/// The list, which is read when it is first asked of: few games do, and it is as long as
/// the game has assets.
#[derive(Default)]
enum List {
    #[default]
    None,
    Unread(Vec<u8>),
    Read(Table),
}

type Then = Box<dyn FnOnce(&Rc<Shared>, &Lua)>;

#[derive(Default)]
pub(crate) struct DetailState {
    /// Whether the host is still to bring the list.
    coming: Cell<bool>,
    list: RefCell<List>,
    waiting: RefCell<Vec<Then>>,
}

impl Runtime {
    /// Says that the host brings what the game's pack says of its assets, with
    /// [`details_loaded`](Self::details_loaded). What asks for it waits until then.
    /// Without it, nothing is known of any asset.
    pub fn feed_details(&self) {
        self.shared.assets.details.coming.set(true);
        self.shared.players.borrow_mut().wait_for_looks();
    }

    /// Gives the list as the pack has it, or nothing if there is none.
    pub fn details_loaded(&self, list: Option<&[u8]>) {
        let state = &self.shared.assets.details;
        if let Some(list) = list {
            *state.list.borrow_mut() = List::Unread(list.to_vec());
        }
        {
            let mut players = self.shared.players.borrow_mut();
            players.set_offered(list.unwrap_or_default());
        }
        state.coming.set(false);
        for then in std::mem::take(&mut *state.waiting.borrow_mut()) {
            then(&self.shared, &self.lua);
        }
    }
}

/// Calls `then` once what the pack says is here: now, if it is or is not to come.
pub(crate) fn when_known(
    shared: &Rc<Shared>,
    lua: &Lua,
    then: impl FnOnce(&Rc<Shared>, &Lua) + 'static,
) {
    let state = &shared.assets.details;
    if state.coming.get() {
        state.waiting.borrow_mut().push(Box::new(then));
    } else {
        then(shared, lua);
    }
}

/// Resumes the thread with what `answer` finds, once the list is here.
fn answer(
    shared: &Rc<Shared>,
    lua: &Lua,
    thread: Thread,
    answer: impl FnOnce(&Rc<Shared>, &Lua) -> mlua::Result<LuaValue> + 'static,
) {
    when_known(shared, lua, move |shared, lua| {
        let found = answer(shared, lua).map(|value| vec![value]);
        settle(shared, lua, thread, found);
    });
}

/// One part of the list, such as `Assets`.
fn part(shared: &Shared, lua: &Lua, name: &str) -> Option<Table> {
    let list = &mut *shared.assets.details.list.borrow_mut();
    if let List::Unread(text) = list {
        *list = match json::decode(lua, text) {
            Ok(Some(LuaValue::Table(read))) => List::Read(read),
            _ => List::None,
        };
    }
    match list {
        List::Read(list) => list.raw_get(name).ok(),
        _ => None,
    }
}

/// What a part says of one id.
fn entry(shared: &Shared, lua: &Lua, name: &str, id: i64) -> Option<Table> {
    part(shared, lua, name)?.raw_get(id.to_string()).ok()
}

/// The name of an asset, or nothing where none is known.
pub(crate) fn name_of(shared: &Shared, lua: &Lua, id: i64) -> mlua::Result<String> {
    let found = entry(shared, lua, "Assets", id);
    let name = found.map(|found| found.raw_get::<Option<String>>("Name"));
    Ok(name.transpose()?.flatten().unwrap_or_default())
}

/// A copy that a script may change.
fn copy(lua: &Lua, from: &Table) -> mlua::Result<Table> {
    let made = lua.create_table()?;
    for pair in from.pairs::<LuaValue, LuaValue>() {
        let (key, value) = pair?;
        let value = match value {
            LuaValue::Table(inner) => LuaValue::Table(copy(lua, &inner)?),
            value => value,
        };
        made.raw_set(key, value)?;
    }
    Ok(made)
}

/// The details of an asset, or the failure that there are none.
fn product(shared: &Shared, lua: &Lua, id: i64) -> mlua::Result<LuaValue> {
    match entry(shared, lua, "Assets", id) {
        Some(found) => copy(lua, &found).map(LuaValue::Table),
        None => fail(format!(
            "the game's own files say nothing of the asset {id}"
        )),
    }
}

fn product_info(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let id = asset_arg(args, 1)?;
    let of = match from_lua(args.get(2)) {
        Ok(Value::Nil) => INFO_ASSET,
        Ok(Value::Enum(item)) if &*item.enum_name == "InfoType" => item.value,
        Ok(Value::Number(number)) if number >= 0.0 => number as u32,
        _ => return cannot_cast(args.get(2), "InfoType"),
    };
    answer(shared, lua, thread, move |shared, lua| match of {
        INFO_ASSET => product(shared, lua, id),
        INFO_BUNDLE => bundle_of(shared, lua, id),
        INFO_PRODUCT => sold_info(shared, lua, Goods::Product, id),
        INFO_PASS => sold_info(shared, lua, Goods::Pass, id),
        _ => fail(format!(
            "{SUBSCRIPTION_INFO} is what tells of a subscription"
        )),
    });
    Ok(())
}

/// Where the list has what is sold.
fn goods_part(goods: Goods) -> &'static str {
    match goods {
        Goods::Product => "Products",
        Goods::Pass => "Passes",
        Goods::Subscription => "Subscriptions",
    }
}

fn sold_info(shared: &Shared, lua: &Lua, goods: Goods, id: i64) -> mlua::Result<LuaValue> {
    match entry(shared, lua, goods_part(goods), id) {
        Some(found) => copy(lua, &found).map(LuaValue::Table),
        None => {
            let (what, list) = match goods {
                Goods::Product => ("developer product", "products"),
                Goods::Pass => ("game pass", "passes"),
                Goods::Subscription => ("subscription", "subscriptions"),
            };
            let id = goods.id_text(id);
            fail(format!(
                "the game's project says nothing of the {what} {id}: it is to be in \
                 [[purchases.{list}]]"
            ))
        }
    }
}

/// What a product, a pass or a subscription is called and costs.
pub(crate) struct Sold {
    pub(crate) name: String,
    /// Its price as scripts know it, and in real money; `None` for one not for sale. The first
    /// is 0 for a subscription whose price is in real money.
    pub(crate) price: Option<(u64, Money)>,
}

/// What the list says of something the game sells, if it knows it.
pub(crate) fn sold(shared: &Shared, lua: &Lua, goods: Goods, id: i64) -> Option<Sold> {
    let found = entry(shared, lua, goods_part(goods), id)?;
    let robux: Option<f64> = found.raw_get("PriceInRobux").ok()?;
    let worth = part(shared, lua, "Purchases")?;
    let currency: String = worth.raw_get("Currency").ok()?;
    let each: f64 = worth.raw_get("Robux").ok()?;
    let amount: Option<String> = found.raw_get("Price").ok()?;
    let amount = amount.and_then(|amount| Money::parse(&amount, &currency));
    let in_money = amount.map(|amount| (0, amount));
    let in_robux = robux.map(|robux| robux as u64).and_then(|robux| {
        let money = Money::of_robux(robux, each, &currency)?;
        Some((robux, money))
    });
    Some(Sold {
        name: found.raw_get("Name").ok()?,
        price: in_money.or(in_robux),
    })
}

/// Whether the game has any subscription for sale.
pub(crate) fn offers_subscriptions(shared: &Shared, lua: &Lua) -> bool {
    let all = part(shared, lua, goods_part(Goods::Subscription));
    let ids = all.iter().flat_map(Table::pairs::<String, LuaValue>);
    let mut ids = ids.filter_map(|pair| pair.ok()?.0.parse().ok());
    ids.any(|id| {
        sold(shared, lua, Goods::Subscription, id).is_some_and(|sold| sold.price.is_some())
    })
}

/// The number of the subscription whose subscribers count as members of Roblox Premium.
pub(crate) fn premium(shared: &Shared, lua: &Lua) -> Option<i64> {
    let text: String = part(shared, lua, "Purchases")?.raw_get("Premium").ok()?;
    text.parse().ok()
}

/// The id of a subscription, as `EXP-11111111`.
pub(crate) fn subscription_arg(args: &Args, at: usize) -> mlua::Result<i64> {
    let given = args.get(at);
    let LuaValue::String(text) = given else {
        return cannot_cast(given, "string");
    };
    let text = text.to_string_lossy();
    match subscription_number(&text) {
        Some(number) => Ok(number),
        None => fail(format!(
            "{text} is not the id of a subscription, which is as EXP-11111111"
        )),
    }
}

fn subscription_info(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    needs(has_a_player(shared), SUBSCRIPTION_INFO, "client")?;
    let id = subscription_arg(args, 1)?;
    answer(shared, lua, thread, move |shared, lua| {
        let LuaValue::Table(found) = sold_info(shared, lua, Goods::Subscription, id)? else {
            return Ok(LuaValue::Nil);
        };
        let price = sold(shared, lua, Goods::Subscription, id).and_then(|sold| sold.price);
        let amount = price.map(|(_, amount)| amount);
        let game = {
            let model = shared.model.borrow();
            let name = model.read(model.root()).text("Name");
            name.unwrap_or_default().to_string()
        };
        let month = Value::enum_item("SubscriptionPeriod", 0);
        let told = lua.create_table()?;
        for name in ["Name", "Description", "IconImageAssetId"] {
            told.raw_set(name, found.raw_get::<LuaValue>(name)?)?;
        }
        told.raw_set("SubscriptionPeriod", shared.to_lua(lua, &month)?)?;
        let shown = amount.map_or_else(String::new, |amount| amount.to_string());
        told.raw_set("DisplayPrice", shown)?;
        told.raw_set("DisplaySubscriptionPeriod", "/month")?;
        told.raw_set("SubscriptionProviderName", game)?;
        told.raw_set("IsForSale", amount.is_some())?;
        // To compare one price with another by, in the smallest coin there is.
        told.raw_set("PriceTier", amount.map_or(0, |amount| amount.parts) as f64)?;
        told.raw_set("PriceInRobux", price.map_or(0, |(robux, _)| robux) as f64)?;
        Ok(LuaValue::Table(told))
    });
    Ok(())
}

fn developer_products(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    _: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    when_known(shared, lua, move |shared, lua| {
        let items = (|| {
            let items = lua.create_table()?;
            let all = part(shared, lua, goods_part(Goods::Product));
            for pair in all.iter().flat_map(Table::pairs::<LuaValue, Table>) {
                items.raw_push(copy(lua, &pair?.1)?)?;
            }
            Ok(items)
        })();
        let page = items.map(|items| Page {
            items,
            cursor: String::new(),
            next: None,
        });
        show(shared, lua, thread, Target::New("StandardPages"), page);
    });
    Ok(())
}

fn bundle_of(shared: &Shared, lua: &Lua, id: i64) -> mlua::Result<LuaValue> {
    match entry(shared, lua, "Bundles", id) {
        Some(found) => copy(lua, &found).map(LuaValue::Table),
        None => fail("HTTP 400 (Bad Request)"),
    }
}

fn bundle(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let id = asset_arg(args, 1)?;
    answer(shared, lua, thread, move |shared, lua| {
        bundle_of(shared, lua, id)
    });
    Ok(())
}

/// The assets of a package, which is what a bundle was before there were bundles: those
/// the bundle of the same id lists.
fn package(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let id = asset_arg(args, 1)?;
    answer(shared, lua, thread, move |shared, lua| {
        let Some(found) = entry(shared, lua, "Bundles", id) else {
            return fail(format!(
                "the game's own files say nothing of the package {id}"
            ));
        };
        let ids = lua.create_table()?;
        let items: Option<Table> = found.raw_get("Items")?;
        for item in items.iter().flat_map(Table::sequence_values::<Table>) {
            let item = item?;
            let kind: Option<String> = item.raw_get("Type")?;
            if kind.is_none_or(|kind| kind == "Asset") {
                ids.raw_push(item.raw_get::<LuaValue>("Id")?)?;
            }
        }
        Ok(LuaValue::Table(ids))
    });
    Ok(())
}

fn places(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    _: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    when_known(shared, lua, move |shared, lua| {
        let items = match part(shared, lua, "Places") {
            Some(places) => copy(lua, &places),
            None => lua.create_table(),
        };
        let page = items.map(|items| Page {
            items,
            cursor: String::new(),
            next: None,
        });
        show(shared, lua, thread, Target::New("StandardPages"), page);
    });
    Ok(())
}

/// The sound a call names, by a number, a text of one or a content id.
fn sound_id(given: &LuaValue) -> mlua::Result<i64> {
    match given {
        LuaValue::Integer(id) => Ok(*id as f64 as i64),
        LuaValue::Number(id) => Ok(*id as i64),
        LuaValue::String(text) => {
            let text = text.to_string_lossy();
            let id = text.parse().ok();
            let id = id.or_else(|| i64::try_from(asset_id(&text)?).ok());
            id.map_or_else(|| cannot_cast(given, "int64"), Ok)
        }
        _ => cannot_cast(given, "int64"),
    }
}

fn audio(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let LuaValue::Table(list) = args.get(1) else {
        return cannot_cast(args.get(1), "Array");
    };
    let mut ids = Vec::new();
    for given in list.sequence_values::<LuaValue>() {
        ids.push(sound_id(&given?)?);
    }
    if ids.len() > MOST_SOUNDS {
        return fail(format!(
            "at most {MOST_SOUNDS} sounds may be asked of at once"
        ));
    }
    answer(shared, lua, thread, move |shared, lua| {
        let told = lua.create_table()?;
        for id in ids {
            let one = lua.create_table()?;
            one.raw_set("AssetId", id.to_string())?;
            // Of one that is not there only the id is told, as documented.
            let found = entry(shared, lua, "Assets", id);
            let seconds = found.as_ref().map(|found| found.raw_get("Duration"));
            let seconds: Option<f64> = seconds.transpose()?.flatten();
            if let (Some(found), Some(seconds)) = (found, seconds) {
                let text = |name: &str| found.raw_get::<Option<String>>(name);
                let title = text("Title")?.or(text("Name")?).unwrap_or_default();
                one.raw_set("Title", title)?;
                one.raw_set("Artist", text("Artist")?.unwrap_or_default())?;
                one.raw_set("Duration", seconds)?;
                let music = text("AudioType")?.as_deref() == Some("Music");
                let kind = if music { MUSIC } else { SOUND_EFFECT };
                let kind = Value::enum_item("AudioSubType", kind);
                one.raw_set("AudioType", shared.to_lua(lua, &kind)?)?;
            }
            told.raw_push(one)?;
        }
        Ok(LuaValue::Table(told))
    });
    Ok(())
}

fn creator(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let id = asset_arg(args, 1)?;
    answer(shared, lua, thread, move |shared, lua| {
        let LuaValue::Table(found) = product(shared, lua, id)? else {
            return Ok(LuaValue::Nil);
        };
        let creator: Option<Table> = found.raw_get("Creator")?;
        creator.map_or(Ok(LuaValue::Number(0.0)), |creator| {
            creator.raw_get("CreatorTargetId")
        })
    });
    Ok(())
}

/// The library of sounds is the platform's: a search finds none.
fn search_audio(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    _: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let page = Page {
        items: lua.create_table()?,
        cursor: String::new(),
        next: None,
    };
    show(shared, lua, thread, Target::New("AudioPages"), Ok(page));
    Ok(())
}

fn not_here(_: &Lua, _: &Rc<Shared>, _: InstanceId, _: &Args, _: Thread) -> mlua::Result<()> {
    fail("this game has no platform to keep a place or an asset on")
}
