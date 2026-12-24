//! The settings objects games ask for: what `UserSettings()` and `settings()` give, and
//! `Stats`. A game that runs by itself has no platform menu behind them, so the player's
//! settings hold their defaults until a script changes one, and are not kept.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use mlua::{Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::{InstanceId, Value};

use crate::runtime::call::{fail, guard, or_fail, Args};
use crate::runtime::Shared;

const USER: &str = "UserSettings";
const GAME: &str = "UserGameSettings";
const GLOBAL: &str = "GlobalSettings";
const STATS: &str = "Stats";

/// The signals of these classes. `StudioModeChanged` never fires.
pub(crate) const SIGNALS: [(&str, &[&str]); 1] =
    [(GAME, &["FullscreenChanged", "StudioModeChanged"])];

/// The methods only some classes have.
pub(crate) const METHODS: [(&str, &str); 18] = [
    ("IsUserFeatureEnabled", USER),
    ("Reset", USER),
    ("GetFFlag", GLOBAL),
    ("GetFVariable", GLOBAL),
    ("GetCameraYInvertValue", GAME),
    ("GetOnboardingCompleted", GAME),
    ("SetOnboardingCompleted", GAME),
    ("InFullScreen", GAME),
    ("InStudioMode", GAME),
    ("SetCameraYInvertVisible", GAME),
    ("SetGamepadCameraSensitivityVisible", GAME),
    ("GetTotalMemoryUsageMb", STATS),
    ("GetMemoryUsageMbForTag", STATS),
    ("GetMemoryCategoryNames", STATS),
    ("GetMemoryUsageMbAllCategories", STATS),
    ("GetHarmonyQualityLevel", STATS),
    ("SetHarmonyMemoryTarget", STATS),
    ("ResetHarmonyMemoryTarget", STATS),
];

/// The one memory category there is anything to say of: what Luau holds.
const LUAU_MEMORY: &str = "LuaHeap";

/// The settings objects, made when first asked for.
#[derive(Default)]
pub(crate) struct SettingsState {
    user: OnceCell<InstanceId>,
    game: OnceCell<InstanceId>,
    global: OnceCell<InstanceId>,
    /// The parts of the platform's own introduction a script said were seen.
    onboarded: RefCell<HashSet<String>>,
    /// Whether the host's window fills the screen.
    fullscreen: Cell<bool>,
}

fn made(shared: &Shared, cell: &OnceCell<InstanceId>, class: &str) -> mlua::Result<InstanceId> {
    if let Some(&id) = cell.get() {
        return Ok(id);
    }
    let id = or_fail(shared.model.borrow_mut().create_unchecked(class))?;
    Ok(*cell.get_or_init(|| id))
}

/// The host's window fills the screen from now on, or no longer does.
pub(crate) fn fullscreen(shared: &Shared, is: bool) {
    if shared.settings.fullscreen.replace(is) == is {
        return;
    }
    if let Some(&id) = shared.settings.game.get() {
        crate::runtime::signal::fire(shared, id, "FullscreenChanged", &[Value::Bool(is)]);
    }
}

/// The service of a settings object, or `None` if the class is not one of its services.
pub(crate) fn service(
    shared: &Shared,
    settings: InstanceId,
    class: &str,
) -> mlua::Result<Option<InstanceId>> {
    let state = &shared.settings;
    if state.user.get() == Some(&settings) && class == GAME {
        return made(shared, &state.game, GAME).map(Some);
    }
    Ok(None)
}

/// What a settings object has as a child would be: `UserSettings().GameSettings`.
pub(crate) fn child(
    shared: &Shared,
    settings: InstanceId,
    name: &str,
) -> mlua::Result<Option<InstanceId>> {
    match name {
        "GameSettings" => service(shared, settings, GAME),
        _ => Ok(None),
    }
}

/// Makes `Stats.InstanceCount` true before it is read.
pub(crate) fn count_instances(shared: &Shared, stats: InstanceId) {
    let mut model = shared.model.borrow_mut();
    if model.is_a(stats, STATS) != Ok(true) {
        return;
    }
    let count = model.descendants(model.root()).map_or(0, |all| all.len());
    let _ = model.set_unchecked_quietly(stats, "InstanceCount", Value::Number(count as f64));
}

fn megabytes(lua: &Lua) -> f64 {
    lua.used_memory() as f64 / (1024.0 * 1024.0)
}

type Answer = fn(&Lua, &Shared, &Args) -> mlua::Result<LuaValue>;

/// Adds the methods to the method table the glue wraps, and what gives the objects.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let s = shared.clone();
    raw.raw_set(
        "user_settings",
        guard(lua, "UserSettings", move |lua, _| {
            let id = made(&s, &s.settings.user, USER)?;
            s.instance(lua, id)
        })?,
    )?;
    let s = shared.clone();
    raw.raw_set(
        "global_settings",
        guard(lua, "settings", move |lua, _| {
            let id = made(&s, &s.settings.global, GLOBAL)?;
            s.instance(lua, id)
        })?,
    )?;
    let s = shared.clone();
    raw.raw_set(
        "stats",
        guard(lua, "stats", move |lua, _| {
            let id = or_fail(s.model.borrow_mut().create_service(STATS))?;
            s.instance(lua, id)
        })?,
    )?;

    let methods: Table = raw.raw_get("methods")?;
    let nothing: Answer = |_, _, _| Ok(LuaValue::Nil);
    let no: Answer = |_, _, _| Ok(LuaValue::Boolean(false));
    let answers: [(&'static str, Answer); 18] = [
        ("IsUserFeatureEnabled", |_, _, args| {
            args.cast_string(1)?;
            Ok(LuaValue::Boolean(false))
        }),
        ("Reset", |_, shared, _| {
            if let Some(&id) = shared.settings.game.get() {
                let mut model = shared.model.borrow_mut();
                let set: Vec<String> = model
                    .properties(id)
                    .map(|all| all.map(|(name, _)| name.to_owned()).collect())
                    .unwrap_or_default();
                let classes = model.class_db().clone();
                for name in set {
                    if let Some(default) = classes.default(GAME, &name) {
                        or_fail(model.set(id, &name, default.clone()))?;
                    }
                }
            }
            Ok(LuaValue::Nil)
        }),
        ("GetFFlag", |_, _, args| {
            fail(format!("{} is not a valid flag", args.cast_string(1)?))
        }),
        ("GetFVariable", |_, _, args| {
            fail(format!("{} is not a valid variable", args.cast_string(1)?))
        }),
        ("GetCameraYInvertValue", |_, _, _| Ok(LuaValue::Number(1.0))),
        ("GetOnboardingCompleted", |_, shared, args| {
            let seen = shared.settings.onboarded.borrow();
            Ok(LuaValue::Boolean(seen.contains(&args.cast_string(1)?)))
        }),
        ("SetOnboardingCompleted", |_, shared, args| {
            let id = args.cast_string(1)?;
            shared.settings.onboarded.borrow_mut().insert(id);
            Ok(LuaValue::Nil)
        }),
        ("InFullScreen", |_, shared, _| {
            Ok(LuaValue::Boolean(shared.settings.fullscreen.get()))
        }),
        ("InStudioMode", no),
        ("SetCameraYInvertVisible", nothing),
        ("SetGamepadCameraSensitivityVisible", nothing),
        ("GetTotalMemoryUsageMb", |lua, _, _| {
            Ok(LuaValue::Number(megabytes(lua)))
        }),
        ("GetMemoryUsageMbForTag", |lua, shared, args| {
            let tag = crate::values::from_lua(args.get(1)).unwrap_or(Value::Nil);
            let is_luau = match &tag {
                Value::Enum(item) => {
                    let model = shared.model.borrow();
                    let wanted = model
                        .class_db()
                        .enum_item("DeveloperMemoryTag", LUAU_MEMORY);
                    wanted.is_some_and(|wanted| wanted.value == item.value)
                }
                Value::String(name) => &**name == LUAU_MEMORY,
                _ => return args.bad(1, "DeveloperMemoryTag"),
            };
            let used = if is_luau { megabytes(lua) } else { 0.0 };
            Ok(LuaValue::Number(used))
        }),
        ("GetMemoryCategoryNames", |lua, _, _| {
            Ok(LuaValue::Table(lua.create_sequence_from([LUAU_MEMORY])?))
        }),
        ("GetMemoryUsageMbAllCategories", |lua, _, _| {
            Ok(LuaValue::Table(lua.create_sequence_from([megabytes(lua)])?))
        }),
        ("GetHarmonyQualityLevel", |_, _, _| {
            Ok(LuaValue::Number(0.0))
        }),
        ("SetHarmonyMemoryTarget", nothing),
        ("ResetHarmonyMemoryTarget", nothing),
    ];
    for (name, answer) in answers {
        let s = shared.clone();
        let function = guard(lua, name, move |lua, args| {
            args.this()?;
            Ok(MultiValue::from_vec(vec![answer(lua, &s, &args)?]))
        })?;
        methods.raw_set(name, function)?;
    }
    Ok(())
}
