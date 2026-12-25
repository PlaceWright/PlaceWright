//! The lists of the data stores: of stores, keys and versions, and an ordered store in
//! its order. Each comes a page at a time.

use std::rc::Rc;

use mlua::{Lua, Thread, Value as LuaValue};
use placewright_core::{InstanceId, Value};
use placewright_roles::{
    DataReply, DataRequest, DataResult, ListKeys, ListStores, ListVersions, Sorted,
};

use super::budget;
use super::data::{
    ask, failure, opened, store_and_key, unexpected, whole, Ask, ORDERED, ORDERED_GETS, SERVICE,
    STANDARD,
};
use super::pages::{show, Page, Target};
use super::{reachable, Then};
use crate::runtime::call::{fail, number_of, Args};
use crate::runtime::services::{make_loose, Does, ServiceMethod};
use crate::runtime::Shared;
use crate::values::from_lua;

pub(super) const METHODS: &[ServiceMethod] = &[
    (SERVICE, "ListDataStoresAsync", Does::Waits(list_stores)),
    (ORDERED, "GetSortedAsync", Does::Waits(get_sorted)),
    (STANDARD, "ListVersionsAsync", Does::Waits(list_versions)),
    (STANDARD, "ListKeysAsync", Does::Waits(list_keys)),
];

/// The entries on a page when a script does not say, and the most it may say.
const STORES_ON_PAGE: (u32, u32) = (32, 100);
const KEYS_ON_PAGE: (u32, u32) = (50, 100);
const VERSIONS_ON_PAGE: (u32, u32) = (1024, 1024);
const SORTED_ON_PAGE: (u32, u32) = (50, 100);

/// How many entries a page has: what the argument says, or the usual number for none.
fn page_size(args: &Args, index: usize, (usual, most): (u32, u32)) -> mlua::Result<u32> {
    let given = match args.get(index) {
        LuaValue::Nil => 0.0,
        _ => args.cast_number(index)?,
    };
    if given == 0.0 {
        return Ok(usual);
    }
    if given.fract() != 0.0 || !(1.0..=f64::from(most)).contains(&given) {
        return fail("106: PageSize must be within a predefined range.");
    }
    Ok(given as u32)
}

fn optional_text(args: &Args, index: usize) -> mlua::Result<String> {
    match args.get(index) {
        LuaValue::Nil => Ok(String::new()),
        _ => args.cast_string(index),
    }
}

/// The place a cursor says a listing goes on from; none for the start.
fn cursor(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

/// Makes the request of a listing, refusing it at once if its budget is used up.
fn ask_list(
    shared: &Rc<Shared>,
    request: DataRequest,
    dropped: &'static str,
    then: Then<DataResult>,
) -> mlua::Result<()> {
    ask(
        shared,
        Ask {
            request,
            uses: vec![(budget::STANDARD_LIST, 1.0)],
            writes: false,
            queue: None,
            dropped,
            then,
        },
    )
}

/// Takes the one entry too many that a page asks for off it. Returns whether there was
/// one, and so another page.
fn more<T>(items: &mut Vec<T>, size: u32) -> bool {
    let more = items.len() > size as usize;
    items.truncate(size as usize);
    more
}

fn stores_page(
    shared: &Rc<Shared>,
    thread: Thread,
    target: Target,
    mut list: ListStores,
) -> mlua::Result<()> {
    let size = list.limit - 1;
    list.now_ms = shared.stores.unix_ms();
    let request = DataRequest::ListStores(list.clone());
    let then: Then<DataResult> = Box::new(move |shared, lua, reply| {
        let page = (|| {
            let mut stores = match reply.map_err(failure)? {
                DataReply::Stores(stores) => stores,
                other => return unexpected(&other),
            };
            let more = more(&mut stores, size);
            let items = lua.create_table()?;
            for store in &stores {
                let properties = [
                    ("DataStoreName", Value::string(&*store.name)),
                    ("CreatedTime", Value::Number(store.created_ms as f64)),
                    ("UpdatedTime", Value::Number(store.updated_ms as f64)),
                ];
                let id = make_loose(shared, "DataStoreInfo", properties)?;
                items.raw_push(shared.instance(lua, id)?)?;
            }
            list.after = stores.pop().map(|store| store.name).filter(|_| more);
            Ok(Page {
                items,
                cursor: list.after.clone().unwrap_or_default(),
                next: more.then(|| {
                    Rc::new(move |shared: &Rc<Shared>, thread, target| {
                        stores_page(shared, thread, target, list.clone())
                    }) as _
                }),
            })
        })();
        show(shared, lua, thread, target, page);
    });
    let dropped = "ListDataStoresAsync request dropped. Request was throttled.";
    ask_list(shared, request, dropped, then)
}

fn list_stores(
    _: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    reachable(shared, SERVICE)?;
    let list = ListStores {
        game: shared.stores.game(),
        prefix: optional_text(args, 1)?,
        // The store with no name is not one a script made.
        after: Some(optional_text(args, 3)?),
        limit: page_size(args, 2, STORES_ON_PAGE)? + 1,
        now_ms: 0,
    };
    stores_page(shared, thread, Target::New("DataStoreListingPages"), list)
}

fn keys_page(
    shared: &Rc<Shared>,
    thread: Thread,
    target: Target,
    mut list: ListKeys,
) -> mlua::Result<()> {
    let size = list.limit - 1;
    list.now_ms = shared.stores.unix_ms();
    let request = DataRequest::ListKeys(list.clone());
    let then: Then<DataResult> = Box::new(move |shared, lua, reply| {
        let page = (|| {
            let mut keys = match reply.map_err(failure)? {
                DataReply::Keys(keys) => keys,
                other => return unexpected(&other),
            };
            let more = more(&mut keys, size);
            let items = lua.create_table()?;
            for key in &keys {
                let name = [("KeyName", Value::string(&**key))];
                let id = make_loose(shared, "DataStoreKey", name)?;
                items.raw_push(shared.instance(lua, id)?)?;
            }
            list.after = keys.pop().filter(|_| more);
            Ok(Page {
                items,
                cursor: list.after.clone().unwrap_or_default(),
                next: more.then(|| {
                    Rc::new(move |shared: &Rc<Shared>, thread, target| {
                        keys_page(shared, thread, target, list.clone())
                    }) as _
                }),
            })
        })();
        show(shared, lua, thread, target, page);
    });
    let dropped = "ListKeysAsync request dropped. Request was throttled.";
    ask_list(shared, request, dropped, then)
}

fn list_keys(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let store = opened(shared, id)?;
    let list = ListKeys {
        game: shared.stores.game(),
        store: store.name,
        scope: store.scope,
        prefix: optional_text(args, 1)?,
        after: cursor(optional_text(args, 3)?),
        limit: page_size(args, 2, KEYS_ON_PAGE)? + 1,
        exclude_deleted: matches!(args.get(4), LuaValue::Boolean(true)),
        now_ms: 0,
    };
    keys_page(shared, thread, Target::New("DataStoreKeyPages"), list)
}

fn versions_page(
    shared: &Rc<Shared>,
    thread: Thread,
    target: Target,
    mut list: ListVersions,
) -> mlua::Result<()> {
    let size = list.limit - 1;
    list.now_ms = shared.stores.unix_ms();
    let request = DataRequest::ListVersions(list.clone());
    let then: Then<DataResult> = Box::new(move |shared, lua, reply| {
        let page = (|| {
            let mut versions = match reply.map_err(failure)? {
                DataReply::Versions(versions) => versions,
                other => return unexpected(&other),
            };
            let more = more(&mut versions, size);
            let items = lua.create_table()?;
            for version in &versions {
                let properties = [
                    ("Version", Value::string(version.version.0.to_string())),
                    ("CreatedTime", Value::Number(version.created_ms as f64)),
                    ("IsDeleted", Value::Bool(version.deleted)),
                ];
                let id = make_loose(shared, "DataStoreObjectVersionInfo", properties)?;
                items.raw_push(shared.instance(lua, id)?)?;
            }
            list.after = versions.pop().map(|version| version.version);
            Ok(Page {
                items,
                cursor: String::new(),
                next: more.then(|| {
                    Rc::new(move |shared: &Rc<Shared>, thread, target| {
                        versions_page(shared, thread, target, list.clone())
                    }) as _
                }),
            })
        })();
        show(shared, lua, thread, target, page);
    });
    let dropped = "ListVersionsAsync request dropped. Request was throttled.";
    ask_list(shared, request, dropped, then)
}

fn list_versions(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let (_, key) = store_and_key(shared, id, args)?;
    let ascending = match from_lua(args.get(2)) {
        Ok(Value::Nil) => true,
        Ok(Value::Enum(item)) if &*item.enum_name == "SortDirection" => item.value == 0,
        _ => return args.bad(2, "SortDirection"),
    };
    let time = |index: usize| match args.get(index) {
        LuaValue::Nil => Ok(None),
        _ => args
            .cast_number(index)
            .map(|ms| (ms > 0.0).then_some(ms as u64)),
    };
    let list = ListVersions {
        key,
        ascending,
        from_ms: time(3)?,
        to_ms: time(4)?,
        after: None,
        limit: page_size(args, 5, VERSIONS_ON_PAGE)? + 1,
        now_ms: 0,
    };
    versions_page(shared, thread, Target::New("DataStoreVersionPages"), list)
}

fn sorted_page(
    shared: &Rc<Shared>,
    thread: Thread,
    target: Target,
    mut list: Sorted,
) -> mlua::Result<()> {
    let size = list.limit - 1;
    let request = DataRequest::Sorted(list.clone());
    let then: Then<DataResult> = Box::new(move |shared, lua, reply| {
        let page = (|| {
            let mut rows = match reply.map_err(failure)? {
                DataReply::Sorted(rows) => rows,
                other => return unexpected(&other),
            };
            let more = more(&mut rows, size);
            let items = lua.create_table()?;
            for (key, value) in &rows {
                let row = lua.create_table()?;
                row.raw_set("key", &**key)?;
                row.raw_set("value", *value as f64)?;
                items.raw_push(row)?;
            }
            list.after = rows.pop().map(|(key, value)| (value, key));
            Ok(Page {
                items,
                cursor: String::new(),
                next: more.then(|| {
                    Rc::new(move |shared: &Rc<Shared>, thread, target| {
                        sorted_page(shared, thread, target, list.clone())
                    }) as _
                }),
            })
        })();
        show(shared, lua, thread, target, page);
    });
    ask(
        shared,
        Ask {
            request,
            uses: vec![(budget::ORDERED_LIST, 1.0)],
            writes: false,
            queue: Some(ORDERED_GETS),
            dropped: "305: GetSorted request dropped. Request was throttled but queue was full.",
            then,
        },
    )
}

fn get_sorted(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let store = opened(shared, id)?;
    let LuaValue::Boolean(ascending) = *args.get(1) else {
        return args.bad(1, "boolean");
    };
    let limit = match args.get(2) {
        LuaValue::Nil => SORTED_ON_PAGE.0,
        // Unlike a listing's, a size of zero is not the usual one.
        given if number_of(given) == Some(0.0) => {
            return fail("106: PageSize must be within a predefined range.")
        }
        _ => page_size(args, 2, SORTED_ON_PAGE)?,
    };
    let end = |index: usize, name: &str| match args.get(index) {
        LuaValue::Nil => Ok(None),
        given => match whole(given) {
            Some(n) => Ok(Some(n)),
            None => fail(format!("106: {name} must be an integer.")),
        },
    };
    let (min, max) = (end(3, "MinValue")?, end(4, "MaxValue")?);
    if min.zip(max).is_some_and(|(min, max)| max < min) {
        return fail("107: MaxValue must be greater than or equal to MinValue.");
    }
    let list = Sorted {
        game: shared.stores.game(),
        store: store.name,
        scope: store.scope.unwrap_or_default(),
        ascending,
        min,
        max,
        after: None,
        limit: limit + 1,
    };
    sorted_page(shared, thread, Target::New("DataStorePages"), list)
}
