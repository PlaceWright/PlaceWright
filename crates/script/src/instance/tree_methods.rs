//! The rest of the methods of `Instance`, `PVInstance`, `Model` and `ServiceProvider`,
//! and `CollectionService`'s: tags, pivots, moving and scaling models, searching by a
//! selector, and a property's default.

use std::rc::Rc;

use mlua::{Function, Lua, Table, Value as LuaValue, Variadic};
use placewright_core::value::CFrame;
use placewright_core::{model, scale, tags, DataModel, Error as TreeError, InstanceId};
use placewright_core::{Signal, Value};
use placewright_terrain::{Live, VOXEL_STUDS};

use crate::instance::selector::Selector;
use crate::instance::{instances, not_a_member, scriptable};
use crate::runtime::call::{fail, guard, instance_of, missing, or_fail, Args};
use crate::runtime::signal::{flush_if_immediate, SignalRef};
use crate::runtime::Shared;

const PLACED: &str = "PVInstance";
const PROVIDER: &str = "ServiceProvider";
const GAME: &str = "DataModel";

/// The methods only some classes have.
pub(crate) const METHODS: [(&str, &str); 42] = [
    ("GetPivot", PLACED),
    ("PivotTo", PLACED),
    ("AddPersistentPlayer", model::CLASS),
    ("RemovePersistentPlayer", model::CLASS),
    ("GetPersistentPlayers", model::CLASS),
    ("BreakJoints", model::CLASS),
    ("breakJoints", model::CLASS),
    ("MakeJoints", model::CLASS),
    ("makeJoints", model::CLASS),
    ("GetBoundingBox", model::CLASS),
    ("GetExtentsSize", model::CLASS),
    ("GetModelCFrame", model::CLASS),
    ("GetModelSize", model::CLASS),
    ("GetPrimaryPartCFrame", model::CLASS),
    ("SetPrimaryPartCFrame", model::CLASS),
    ("GetScale", model::CLASS),
    ("ScaleTo", model::CLASS),
    ("MoveTo", model::CLASS),
    ("moveTo", model::CLASS),
    ("move", model::CLASS),
    ("TranslateBy", model::CLASS),
    ("SetIdentityOrientation", model::CLASS),
    ("ResetOrientationToIdentity", model::CLASS),
    ("FindService", PROVIDER),
    ("FindService", GAME),
    ("getService", PROVIDER),
    ("getService", GAME),
    ("service", PROVIDER),
    ("service", GAME),
    ("IsLoaded", GAME),
    ("BindToClose", GAME),
    ("GetMessage", GAME),
    ("GetRemoteBuildMode", GAME),
    ("IsGearTypeAllowed", GAME),
    ("SavePlace", GAME),
    ("GetTagged", tags::SERVICE),
    ("GetAllTags", tags::SERVICE),
    ("GetInstanceAddedSignal", tags::SERVICE),
    ("GetInstanceRemovedSignal", tags::SERVICE),
    ("GetCollection", tags::SERVICE),
    ("GetCollections", tags::SERVICE),
    ("CreateCollection", tags::SERVICE),
];

/// The classes `CollectionService:GetCollection` finds, whose coming and going its two
/// older signals tell of.
pub(crate) const COLLECTED: [&str; 5] = [
    "Configuration",
    "CustomEvent",
    "CustomEventReceiver",
    "Dialog",
    "VehicleSeat",
];

/// The signals of these classes.
pub(crate) const SIGNALS: [(&str, &[&str]); 5] = [
    ("Instance", &["StyledPropertiesChanged"]),
    (
        tags::SERVICE,
        &["TagAdded", "TagRemoved", "ItemAdded", "ItemRemoved"],
    ),
    (PROVIDER, &["Close", "ServiceAdded", "ServiceRemoving"]),
    (GAME, &["Close", "ServiceAdded", "ServiceRemoving"]),
    (
        GAME,
        &[
            "Loaded",
            "ItemChanged",
            "AllowedGearTypeChanged",
            "ClientMemoryPressureChanged",
            "GraphicsQualityChangeRequest",
            "ServerLifecycleChanged",
            "ServerLowMemoryWarning",
            "ServerRestartScheduled",
        ],
    ),
];

/// How a method reads its instance and what it gives back.
type Ask = fn(&Lua, &Rc<Shared>, InstanceId, &Args) -> mlua::Result<LuaValue>;
type Change = fn(&Rc<Shared>, &mut DataModel, InstanceId, &Args) -> mlua::Result<()>;

/// The instance and the tag of a tag call: `instance:AddTag(tag)`, or the older
/// `CollectionService:AddTag(instance, tag)`.
fn tagged_by(model: &DataModel, args: &Args) -> mlua::Result<(InstanceId, usize)> {
    let this = args.this()?;
    if model.is_a(this, tags::SERVICE) != Ok(true) || !args.get(1).is_userdata() {
        return Ok((this, 1));
    }
    match args.optional_instance(1)? {
        Some(id) => Ok((id, 2)),
        None => missing(1),
    }
}

/// How far a box must rise to be clear of the solid terrain it is in.
fn rise_over_ground(model: &DataModel, (frame, size): &(CFrame, [f32; 3])) -> f32 {
    let terrain = model.service("Workspace").and_then(|workspace| {
        let found = model.find_first_child_of_class(workspace, "Terrain");
        found.ok().flatten()
    });
    let Some(terrain) = terrain else { return 0.0 };
    let Ok(live) = model.attached::<std::cell::RefCell<Live>>(terrain) else {
        return 0.0;
    };
    let mut live = live.borrow_mut();
    if let Some(bytes) = model.read(terrain).bytes("SmoothGrid") {
        live.sync(&bytes);
    }
    let grid = live.grid();
    if grid.is_empty() {
        return 0.0;
    }
    let half: [f32; 3] = std::array::from_fn(|axis| {
        let row = frame.rotation[axis];
        row.iter()
            .zip(size)
            .map(|(turn, side)| (turn * side).abs() / 2.0)
            .sum()
    });
    let low: [f32; 3] = std::array::from_fn(|axis| frame.position[axis] - half[axis] + 0.01);
    let high: [f32; 3] = std::array::from_fn(|axis| frame.position[axis] + half[axis] - 0.01);
    let cell = |at: f32| (at / VOXEL_STUDS).floor() as i32;
    let mut rise = 0.0f32;
    grid.read(low.map(cell), high.map(cell), |at, voxel| {
        let full = voxel.solid_occupancy();
        if full > 0.0 {
            rise = rise.max((at[1] as f32 + full) * VOXEL_STUDS - low[1]);
        }
    });
    rise
}

fn set_pivot(model: &mut DataModel, id: InstanceId, frame: CFrame) -> mlua::Result<()> {
    or_fail(model::pivot_to(model, id, frame))
}

fn move_to(model: &mut DataModel, id: InstanceId, args: &Args) -> mlua::Result<()> {
    let position = args.cast_vector3(1)?;
    or_fail(model::move_to(model, id, position, &rise_over_ground))
}

/// Unparents an instance and everything under it, as the older `Remove` does.
fn remove(model: &mut DataModel, id: InstanceId) -> mlua::Result<()> {
    let mut all = vec![id];
    all.extend(or_fail(model.descendants(id))?);
    for each in all {
        or_fail(model.set_parent(each, None))?;
    }
    Ok(())
}

fn find_service(model: &DataModel, id: InstanceId, args: &Args) -> mlua::Result<LuaValue> {
    let class = args.string(1)?;
    let classes = model.class_db();
    if id != model.root() || !classes.class(&class).is_some_and(|c| c.tags().service) {
        return or_fail(Err(TreeError::NotAService { class }));
    }
    Ok(LuaValue::Nil)
}

/// The primary part of a model an older method needs.
fn needed_part(model: &DataModel, id: InstanceId, method: &str) -> mlua::Result<InstanceId> {
    match model.read(id).instance_of("PrimaryPart", "BasePart") {
        Some(part) => Ok(part),
        None => fail(format!(
            "Model:{method}() failed because no PrimaryPart has been set, or the PrimaryPart \
             no longer exists. Please set Model.PrimaryPart before using this."
        )),
    }
}

const CHANGES: &[(&str, Change)] = &[
    ("AddTag", |_, model, _, args| {
        let (id, at) = tagged_by(model, args)?;
        or_fail(model.add_tag(id, &args.string(at)?))
    }),
    ("RemoveTag", |_, model, _, args| {
        let (id, at) = tagged_by(model, args)?;
        or_fail(model.remove_tag(id, &args.string(at)?))
    }),
    ("PivotTo", |_, model, id, args| {
        set_pivot(model, id, args.cast_cframe(1)?)
    }),
    ("SetPrimaryPartCFrame", |_, model, id, args| {
        let part = needed_part(model, id, "SetPrimaryPartCFrame")?;
        let offset = model.read(part).cframe("PivotOffset");
        let pivot = args
            .cast_cframe(1)?
            .times(&offset.unwrap_or(CFrame::IDENTITY));
        set_pivot(model, id, pivot)
    }),
    ("TranslateBy", |_, model, id, args| {
        let by = args.cast_vector3(1)?;
        let mut pivot = model::pivot(model, id);
        for (axis, by) in pivot.position.iter_mut().zip(by) {
            *axis += by;
        }
        set_pivot(model, id, pivot)
    }),
    ("MoveTo", |_, model, id, args| move_to(model, id, args)),
    ("moveTo", |_, model, id, args| move_to(model, id, args)),
    ("move", |_, model, id, args| move_to(model, id, args)),
    ("ScaleTo", |_, model, id, args| {
        let to = args.cast_number(1)? as f32;
        if !(to.is_finite() && to > 0.0) {
            return fail("Model:ScaleTo() needs a scale factor greater than zero");
        }
        or_fail(scale::scale_to(model, id, to))
    }),
    ("BreakJoints", |_, model, id, _| {
        or_fail(model::break_joints(model, id))
    }),
    ("breakJoints", |_, model, id, _| {
        or_fail(model::break_joints(model, id))
    }),
    ("MakeJoints", |_, model, id, _| {
        or_fail(crate::instance::surfaces::make_joints(model, id))
    }),
    ("makeJoints", |_, model, id, _| {
        or_fail(crate::instance::surfaces::make_joints(model, id))
    }),
    // The two do nothing in the engine either.
    ("SetIdentityOrientation", |_, _, _, _| Ok(())),
    ("ResetOrientationToIdentity", |_, _, _, _| Ok(())),
    ("Remove", |_, model, id, _| remove(model, id)),
    ("remove", |_, model, id, _| remove(model, id)),
    ("AddPersistentPlayer", |s, _, id, args| {
        if let Some(player) = args.optional_instance(1)? {
            let mut kept = s.persistent.borrow_mut();
            let players = kept.entry(id).or_default();
            if !players.contains(&player) {
                players.push(player);
            }
        }
        Ok(())
    }),
    ("RemovePersistentPlayer", |s, _, id, args| {
        if let Some(player) = args.optional_instance(1)? {
            if let Some(players) = s.persistent.borrow_mut().get_mut(&id) {
                players.retain(|kept| *kept != player);
            }
        }
        Ok(())
    }),
    ("ResetPropertyToDefault", |_, model, id, args| {
        let name = args.string(1)?;
        if scriptable(model, id, &name).is_none() {
            return fail(format!("{name} is not a valid property name."));
        }
        or_fail(model.reset(id, &name))
    }),
];

fn texts(lua: &Lua, texts: impl Iterator<Item = Rc<str>>) -> mlua::Result<LuaValue> {
    let table = lua.create_table()?;
    for text in texts {
        table.raw_push(&*text)?;
    }
    Ok(LuaValue::Table(table))
}

fn signal(lua: &Lua, id: InstanceId, signal: Signal) -> mlua::Result<LuaValue> {
    let signal = lua.create_userdata(SignalRef { id, signal })?;
    Ok(LuaValue::UserData(signal))
}

const ASKS: &[(&str, Ask)] = &[
    ("HasTag", |_, s, _, args| {
        let (id, at) = tagged_by(&s.model.borrow(), args)?;
        let tags = or_fail(s.model.borrow().tags(id))?;
        Ok(LuaValue::Boolean(tags.has(&args.string(at)?)))
    }),
    ("GetTags", |lua, s, _, args| {
        let (id, _) = tagged_by(&s.model.borrow(), args)?;
        let tags = or_fail(s.model.borrow().tags(id))?;
        texts(lua, tags.iter().cloned())
    }),
    ("GetTagged", |lua, s, _, args| {
        let found = s.model.borrow().tagged(&args.string(1)?);
        instances(lua, s, &found).map(LuaValue::Table)
    }),
    ("GetAllTags", |lua, s, _, _| {
        let all = s.model.borrow().all_tags();
        texts(lua, all.into_iter())
    }),
    ("GetInstanceAddedSignal", |lua, _, id, args| {
        signal(lua, id, tags::added_signal(&args.string(1)?))
    }),
    ("GetInstanceRemovedSignal", |lua, _, id, args| {
        signal(lua, id, tags::removed_signal(&args.string(1)?))
    }),
    ("GetCollection", |lua, s, _, args| {
        let class = args.string(1)?;
        if !COLLECTED.contains(&&*class) {
            return fail(format!("{class} is not a class GetCollection() can find"));
        }
        let found: Vec<InstanceId> = {
            let model = s.model.borrow();
            let root = model.root();
            let all = model.instances_of(&class);
            all.filter(|id| model.is_descendant_of(*id, root) == Ok(true))
                .collect()
        };
        instances(lua, s, &found).map(LuaValue::Table)
    }),
    ("GetPivot", |lua, s, id, _| {
        let pivot = model::pivot(&s.model.borrow(), id);
        s.to_lua(lua, &Value::CFrame(pivot))
    }),
    ("GetModelCFrame", |lua, s, id, _| {
        let (middle, _) = model::bounding_box(&s.model.borrow(), id);
        s.to_lua(lua, &Value::CFrame(middle))
    }),
    ("GetExtentsSize", |lua, s, id, _| {
        let (_, size) = model::bounding_box(&s.model.borrow(), id);
        s.to_lua(lua, &Value::Vector3(size))
    }),
    ("GetModelSize", |lua, s, id, _| {
        let (_, size) = model::bounding_box(&s.model.borrow(), id);
        s.to_lua(lua, &Value::Vector3(size))
    }),
    ("GetPrimaryPartCFrame", |lua, s, id, _| {
        let frame = {
            let model = s.model.borrow();
            let part = needed_part(&model, id, "GetPrimaryPartCFrame")?;
            or_fail(model.get(part, "CFrame"))?
        };
        s.to_lua(lua, &frame)
    }),
    ("GetScale", |_, s, id, _| {
        let scale = scale::scale(&s.model.borrow(), id);
        Ok(LuaValue::Number(f64::from(scale)))
    }),
    ("GetPersistentPlayers", |lua, s, id, _| {
        let players = s.persistent.borrow().get(&id).cloned().unwrap_or_default();
        instances(lua, s, &players).map(LuaValue::Table)
    }),
    ("FindService", |lua, s, id, args| {
        let found = {
            let model = s.model.borrow();
            find_service(&model, id, args)?;
            model.service(&args.string(1)?)
        };
        found.map_or(Ok(LuaValue::Nil), |found| s.instance(lua, found))
    }),
    ("GetMessage", |lua, _, _, _| {
        Ok(LuaValue::String(lua.create_string("")?))
    }),
    ("GetRemoteBuildMode", |_, _, _, _| {
        Ok(LuaValue::Boolean(false))
    }),
    ("IsGearTypeAllowed", |_, _, _, _| {
        Ok(LuaValue::Boolean(false))
    }),
    ("SavePlace", |_, _, _, _| {
        fail("SavePlace is not available: a running game does not change its place file")
    }),
    ("GetActor", |lua, s, id, _| {
        let found = {
            let model = s.model.borrow();
            let above = |id: &InstanceId| model.parent(*id).ok().flatten();
            std::iter::successors(Some(id), above).find(|id| model.is_a(*id, "Actor") == Ok(true))
        };
        found.map_or(Ok(LuaValue::Nil), |found| s.instance(lua, found))
    }),
    ("QueryDescendants", |lua, s, id, args| {
        let selector = Selector::parse(&args.string(1)?).or_else(fail)?;
        let found = selector.find(&s.model.borrow(), id);
        instances(lua, s, &found).map(LuaValue::Table)
    }),
    ("FindFirstDescendant", |_, _, _, _| {
        fail("FindFirstDescendant is disabled. Use FindFirstChild(name, true) instead")
    }),
    ("IsPropertyModified", |_, s, id, args| {
        let name = args.string(1)?;
        let model = s.model.borrow();
        if scriptable(&model, id, &name).is_none() {
            return fail(format!("{name} is not a valid property name."));
        }
        or_fail(model.is_modified(id, &name)).map(LuaValue::Boolean)
    }),
    // No style sheet reaches a property here, so a styled property is the property.
    ("GetStyled", |lua, s, id, args| {
        let name = args.string(1)?;
        let value = {
            let model = s.model.borrow();
            if scriptable(&model, id, &name).is_none() {
                return Err(not_a_member(&model, id, &name));
            }
            or_fail(model.get(id, &name))?
        };
        s.to_lua(lua, &value)
    }),
    ("GetStyledPropertyChangedSignal", |lua, s, id, args| {
        let name = args.string(1)?;
        if scriptable(&s.model.borrow(), id, &name).is_none() {
            return fail(format!("{name} is not a valid property name."));
        }
        signal(lua, id, Signal::named(format!("Styled {name}")))
    }),
];

/// The older names of methods, each with the current one.
const OLDER: [(&str, &str); 9] = [
    ("children", "GetChildren"),
    ("clone", "Clone"),
    ("destroy", "Destroy"),
    ("findFirstChild", "FindFirstChild"),
    ("getChildren", "GetChildren"),
    ("isDescendantOf", "IsDescendantOf"),
    ("isA", "IsA"),
    ("getService", "GetService"),
    ("service", "GetService"),
];

/// Adds a method that only instances of `class` have here. If the table has one of the
/// same name already, as a `Humanoid` has `MoveTo` too, that one keeps the rest.
fn add(
    lua: &Lua,
    shared: &Rc<Shared>,
    methods: &Table,
    name: &str,
    f: Function,
) -> mlua::Result<()> {
    let other: Option<Function> = methods.raw_get(name)?;
    let Some(other) = other else {
        return methods.raw_set(name, f);
    };
    let classes: Vec<&str> = METHODS
        .iter()
        .filter(|(method, _)| *method == name)
        .map(|(_, class)| *class)
        .collect();
    let s = shared.clone();
    let either = lua.create_function(move |_, args: Variadic<LuaValue>| {
        let ours = args.first().and_then(instance_of).is_some_and(|id| {
            let model = s.model.borrow();
            classes
                .iter()
                .any(|class| model.is_a(id, class) == Ok(true))
        });
        if ours { &f } else { &other }.call::<Variadic<LuaValue>>(args)
    })?;
    methods.raw_set(name, either)
}

/// Adds the methods to the method table the glue wraps. It comes after every other module
/// that adds a method, so that one of the same name is found.
pub(crate) fn register(
    lua: &Lua,
    shared: &Rc<Shared>,
    raw: &Table,
    libraries: &Table,
) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;
    for &(name, change) in CHANGES {
        let s = shared.clone();
        let function = guard(lua, name, move |_, args| {
            change(&s, &mut s.model.borrow_mut(), args.this()?, &args)?;
            flush_if_immediate(&s);
            Ok(())
        })?;
        add(lua, shared, &methods, name, function)?;
    }
    for &(name, ask) in ASKS {
        let s = shared.clone();
        let function = guard(lua, name, move |lua, args| {
            ask(lua, &s, args.this()?, &args)
        })?;
        add(lua, shared, &methods, name, function)?;
    }
    let s = shared.clone();
    let bounding_box = guard(lua, "GetBoundingBox", move |lua, args| {
        let (middle, size) = model::bounding_box(&s.model.borrow(), args.this()?);
        Ok((
            s.to_lua(lua, &Value::CFrame(middle))?,
            s.to_lua(lua, &Value::Vector3(size))?,
        ))
    })?;
    add(lua, shared, &methods, "GetBoundingBox", bounding_box)?;
    for (older, current) in OLDER {
        methods.raw_set(older, methods.raw_get::<Function>(current)?)?;
    }

    let s = shared.clone();
    let from_existing = guard(lua, "fromExisting", move |lua, args| {
        let Some(source) = args.optional_instance(0)? else {
            return args.bad(0, "Instance");
        };
        let copy = {
            let mut model = s.model.borrow_mut();
            let class = or_fail(model.class_name(source))?;
            let info = model.class_db().class(&class).map(|info| info.tags());
            if info.is_none_or(|tags| tags.not_creatable) {
                return or_fail(Err(TreeError::UnableToCreate {
                    class: class.to_string(),
                }));
            }
            or_fail(model.copy_alone(source))?
        };
        s.instance(lua, copy)
    })?;
    let library: Table = libraries.raw_get("Instance")?;
    library.raw_set("fromExisting", from_existing)
}
