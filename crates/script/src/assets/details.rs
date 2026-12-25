//! What a game's own pack says of its assets, its bundles and its places, for the calls
//! of `MarketplaceService` and `AssetService` that ask the platform on Roblox. It is one
//! list, which `placewright_native::details` writes, and both sides have it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mlua::{Lua, Table, Thread, Value as LuaValue};
use placewright_core::value::asset::asset_id;
use placewright_core::{InstanceId, Value};

use super::insert::asset_arg;
use crate::runtime::call::{cannot_cast, fail, Args};
use crate::runtime::services::{settle, Does, ServiceMethod};
use crate::runtime::{Runtime, Shared};
use crate::stores::pages::{show, Page, Target};
use crate::values::{from_lua, json};

pub(super) const ASSETS: &str = "AssetService";
const MARKET: &str = "MarketplaceService";

pub(super) const METHODS: &[ServiceMethod] = &[
    (MARKET, "GetProductInfo", Does::Waits(product_info)),
    (MARKET, "GetProductInfoAsync", Does::Waits(product_info)),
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
const INFO_BUNDLE: u32 = 4;

/// The items of `Enum.AudioSubType`.
const MUSIC: u32 = 1;
const SOUND_EFFECT: u32 = 2;

type Then = Box<dyn FnOnce(&Rc<Shared>, &Lua)>;

#[derive(Default)]
pub(crate) struct DetailState {
    /// Whether the host is still to bring the list.
    coming: Cell<bool>,
    /// The list, once it has come.
    list: RefCell<Option<Table>>,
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
        let read = list.and_then(|list| json::decode(&self.lua, list).ok()?);
        if let Some(LuaValue::Table(read)) = read {
            *state.list.borrow_mut() = Some(read);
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
fn part(shared: &Shared, name: &str) -> Option<Table> {
    let list = shared.assets.details.list.borrow();
    list.as_ref()?.raw_get(name).ok()
}

/// What a part says of one id.
fn entry(shared: &Shared, name: &str, id: i64) -> Option<Table> {
    part(shared, name)?.raw_get(id.to_string()).ok()
}

/// The name of an asset, or nothing where none is known.
pub(crate) fn name_of(shared: &Shared, id: i64) -> mlua::Result<String> {
    let found = entry(shared, "Assets", id);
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
    match entry(shared, "Assets", id) {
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
        _ => fail("this game sells nothing: it has only details of its own assets and bundles"),
    });
    Ok(())
}

fn bundle_of(shared: &Shared, lua: &Lua, id: i64) -> mlua::Result<LuaValue> {
    match entry(shared, "Bundles", id) {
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
        let Some(found) = entry(shared, "Bundles", id) else {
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
        let items = match part(shared, "Places") {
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
            let found = entry(shared, "Assets", id);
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
