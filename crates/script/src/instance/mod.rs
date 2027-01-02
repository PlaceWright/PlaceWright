//! Instances as script values: indexing, methods and `Instance.new`.

pub(crate) mod attributes;
pub(crate) mod collections;
pub(crate) mod instance_methods;
pub(crate) mod makers;
pub(crate) mod refused;
mod selector;
pub(crate) mod tree_methods;
pub(crate) mod unbuilt;
mod worked_out;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::LazyLock;

use rustc_hash::FxHashMap;

use crate::runtime::Code;
use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::datamodel::CHILD_RENAMED;
use placewright_core::{constraint, effects, sensor, value_objects};
use placewright_core::{ClassDb, ConnectionId, DataModel, EnumKey, Error as TreeError, InstanceId};
use placewright_core::{Listener, Signal, Value, ValueType};

use crate::runtime::call::{fail, guard, instance_of, key_text, or_fail, Args};
use crate::runtime::signal::{self, change_foretold, destroy, flush_if_immediate, SignalRef};
use crate::runtime::task::{HostAction, Task};
use crate::runtime::{parallel, OutputLevel, Shared};
use crate::values::{from_lua, script_type_name};

/// Seconds a `WaitForChild` without a timeout waits before it warns.
const INFINITE_YIELD_SECONDS: f64 = 5.0;

/// The longest name of an instance, in characters.
const NAME_LIMIT: usize = 100;

/// The signals a service fires itself, by the service's class: the per-step and
/// per-frame signals of `RunService`, and the input signals of `UserInputService`.
/// Those of characters
/// and players are in `characters`.
pub(crate) const SERVICE_SIGNALS: &[(&str, &[&str])] = &[
    (
        "RunService",
        &[
            "PreAnimation",
            "PreSimulation",
            "PostSimulation",
            "Stepped",
            "Heartbeat",
            "PreRender",
            "RenderStepped",
        ],
    ),
    (
        "UserInputService",
        &[
            "InputBegan",
            "InputChanged",
            "InputEnded",
            "JumpRequest",
            "WindowFocused",
            "WindowFocusReleased",
        ],
    ),
    crate::playback::tween::SIGNALS,
    crate::playback::effects::SIGNALS[0],
    crate::playback::effects::SIGNALS[1],
    crate::playback::effects::SIGNALS[2],
    crate::lighting::SIGNALS,
    crate::world::paths::SIGNALS,
    crate::world::streaming::SIGNALS,
    ("BasePart", &placewright_core::touch::SIGNALS),
    ("BodyPosition", &["ReachedTarget"]),
    ("RocketPropulsion", &["ReachedTarget"]),
    ("Instance", &[crate::instance::attributes::CHANGED]),
    crate::runtime::log::SIGNALS[0],
    crate::runtime::log::SIGNALS[1],
    crate::runtime::log::SIGNALS[2],
    crate::runtime::settings::SIGNALS[0],
    crate::services::SIGNALS,
    crate::runtime::simulating::SIGNALS,
    tree_methods::SIGNALS[0],
    tree_methods::SIGNALS[1],
    tree_methods::SIGNALS[2],
    tree_methods::SIGNALS[3],
    tree_methods::SIGNALS[4],
];

/// Completes what the glue made for the metatable of every instance.
pub(crate) fn complete_meta(lua: &Lua, meta: &Table) -> mlua::Result<()> {
    meta.raw_set("__type", "Instance")?;
    meta.raw_set("__metatable", false)?;
    let text = lua.create_function(|lua, this: LuaValue| {
        let shared = lua.app_data_ref::<Rc<Shared>>();
        let name = shared.and_then(|shared| {
            let model = shared.model.try_borrow().ok()?;
            let name = model.name(instance_of(&this)?).ok()?;
            Some(name.to_string())
        });
        Ok(name.unwrap_or_else(|| "Instance".to_owned()))
    })?;
    meta.raw_set("__tostring", text)
}

/// Sets a property a script may not, or may.
pub(crate) fn set_any(
    model: &mut DataModel,
    id: InstanceId,
    name: &str,
    value: Value,
) -> mlua::Result<()> {
    if model.set(id, name, value.clone()).is_err() {
        or_fail(model.set_unchecked(id, name, value))?;
    }
    Ok(())
}

/// Writes a property scripts cannot set, if it changed.
pub(crate) fn set_if_changed(model: &mut DataModel, id: InstanceId, name: &str, value: Value) {
    if model.get(id, name).ok().as_ref() != Some(&value) {
        // Fails only for an instance already gone, which needs nothing more.
        let _ = model.set_unchecked(id, name, value);
    }
}

fn not_a_member(model: &DataModel, id: InstanceId, member: &str) -> mlua::Error {
    let error = TreeError::NotAMember {
        member: member.to_owned(),
        class: model
            .class_name(id)
            .map(|c| c.to_string())
            .unwrap_or_default(),
        name: model.full_name(id).unwrap_or_default(),
    };
    mlua::Error::RuntimeError(error.to_string())
}

/// The type of a property scripts may use, or `None` if the instance has no such
/// property or scripts cannot see it.
pub(crate) fn scriptable(model: &DataModel, id: InstanceId, name: &str) -> Option<ValueType> {
    match name {
        "Name" | "ClassName" => return Some(ValueType::String),
        "Parent" => return Some(ValueType::Instance),
        _ => {}
    }
    let class = model.class_name(id).ok()?;
    let info = model.class_db().property(&class, name)?;
    (!info.tags.not_scriptable).then(|| info.value_type.clone())
}

/// The classes that have each signal but those every instance has, gone through once and
/// not each time a script names one.
static SIGNAL_CLASSES: LazyLock<FxHashMap<&str, Vec<&str>>> = LazyLock::new(|| {
    let all = SERVICE_SIGNALS
        .iter()
        .chain(crate::interface::gui::SIGNALS)
        .chain(crate::interface::SIGNALS)
        .chain(crate::interface::reaching::SIGNALS)
        .chain(crate::chat::SIGNALS)
        .chain([&crate::camera::SIGNALS])
        .chain(&crate::remote::SIGNALS)
        .chain(&crate::teleport::SIGNALS)
        .chain(&crate::market::SIGNALS)
        .chain(crate::playback::animation::SIGNALS)
        .chain(&crate::playback::sound::SIGNALS)
        .chain([&crate::playback::video::SIGNALS])
        .chain(crate::characters::SIGNALS);
    let mut classes: FxHashMap<&str, Vec<&str>> = FxHashMap::default();
    for (class, names) in all {
        for name in *names {
            classes.entry(name).or_default().push(class);
        }
    }
    classes
});

pub(crate) fn signal_named(model: &DataModel, id: InstanceId, name: &str) -> Option<Signal> {
    Some(match name {
        "Changed" => Signal::Changed,
        "ChildAdded" => Signal::ChildAdded,
        "ChildRemoved" => Signal::ChildRemoved,
        "DescendantAdded" => Signal::DescendantAdded,
        "DescendantRemoving" => Signal::DescendantRemoving,
        "AncestryChanged" => Signal::AncestryChanged,
        "Destroying" => Signal::Destroying,
        _ => {
            let classes = SIGNAL_CLASSES.get(name).into_iter().flatten();
            let fires = classes
                .copied()
                .any(|class| model.is_a(id, class).unwrap_or(false));
            if !fires && !crate::playback::sound::fires_wiring(model, id, name) {
                return None;
            }
            Signal::named(name)
        }
    })
}

/// The name of what a script asks for, in place of an older name of it.
fn newer_name(s: &Shared, id: InstanceId, key: String) -> String {
    match placewright_core::older_names::newer_name(&s.model.borrow(), id, &key) {
        Some(newer) => newer.to_owned(),
        None => key,
    }
}

/// A property as the file or a script set it, whether or not the class data knows it,
/// or else its default.
pub(crate) fn stored(model: &DataModel, id: InstanceId, name: &str) -> Option<Value> {
    let of = model.read(id);
    of.stored(name).or_else(|| of.value(name))
}

/// A script's code: its source text, or the bytecode the packager put in its place.
/// A baked place holds a script's `Source` as bytes, which are always bytecode; a
/// place file holds it as text.
pub(crate) fn source_of(model: &DataModel, id: InstanceId) -> Code {
    match stored(model, id, "Source") {
        Some(Value::String(text)) => Code::Text(text.to_string()),
        Some(Value::Bytes(bytes)) => Code::Bytecode(bytes),
        _ => Code::Text(String::new()),
    }
}

/// A number as Luau's own `tostring` writes it.
fn number_text(lua: &Lua, value: &LuaValue) -> mlua::Result<String> {
    let text = lua.coerce_string(value.clone())?;
    Ok(text.map(|text| text.to_string_lossy()).unwrap_or_default())
}

/// Converts a script value for a property of type `expected`, the way a property set
/// by a script does:
///
/// - a boolean property takes any value, by its truthiness;
/// - a number property takes a string that reads as a number. Any other string, a
///   boolean or nil sets zero and writes an error to the output, without raising;
/// - a string property takes a number, written as `tostring` writes it;
/// - an enum property takes an item, an item's name or an item's number.
fn property_value(
    lua: &Lua,
    shared: &Shared,
    classes: &ClassDb,
    property: &str,
    expected: &ValueType,
    value: &LuaValue,
) -> mlua::Result<Value> {
    let wrong = || {
        fail(format!(
            "Unable to assign property {property}. {} expected, got {}",
            expected.type_name(),
            script_type_name(value)
        ))
    };
    let is_number = matches!(value, LuaValue::Number(_) | LuaValue::Integer(_));
    match (expected, value) {
        (ValueType::Bool, _) => {
            return Ok(Value::Bool(!matches!(
                value,
                LuaValue::Nil | LuaValue::Boolean(false)
            )))
        }
        (
            ValueType::Number | ValueType::Int,
            LuaValue::String(_) | LuaValue::Boolean(_) | LuaValue::Nil,
        ) => {
            let number = lua.coerce_number(value.clone())?.unwrap_or_else(|| {
                shared.emit(
                    OutputLevel::Error,
                    &format!(
                        "value of type {} cannot be converted to a number",
                        value.type_name()
                    ),
                );
                0.0
            });
            return Ok(Value::Number(number));
        }
        (ValueType::String, _) if is_number => {
            return Ok(Value::string(number_text(lua, value)?));
        }
        (ValueType::Enum(enum_name), _) if is_number || value.is_string() => {
            let (item, shown) = match from_lua(value) {
                Ok(Value::String(name)) => (
                    classes.enum_item(enum_name, EnumKey::Name(&name)),
                    format!("\"{name}\""),
                ),
                Ok(Value::Number(n)) => {
                    let whole = n.fract() == 0.0 && n >= 0.0 && n <= f64::from(u32::MAX);
                    let key = whole.then_some(EnumKey::Number(n as u32));
                    (
                        key.and_then(|key| classes.enum_item(enum_name, key)),
                        number_text(lua, value)?,
                    )
                }
                _ => return wrong(),
            };
            return match item {
                Some(item) => Ok(Value::enum_item(enum_name.clone(), item.value)),
                None => fail(format!(
                    "Unable to assign property {property}. Invalid value {shown} for enum {enum_name}"
                )),
            };
        }
        (ValueType::Content, _) => {
            if let Some(mesh) = crate::characters::wraps::mesh_shown(shared, property, value)? {
                return Ok(mesh);
            }
        }
        _ => {}
    }
    from_lua(value).or_else(|_| wrong())
}

pub(crate) fn instances(lua: &Lua, shared: &Shared, ids: &[InstanceId]) -> mlua::Result<Table> {
    let table = lua.create_table_with_capacity(ids.len(), 0)?;
    for id in ids {
        table.raw_push(shared.instance(lua, *id)?)?;
    }
    Ok(table)
}

/// A name as an instance takes it: one that is too long loses its end.
fn short_name(name: Rc<str>) -> Rc<str> {
    match name.char_indices().nth(NAME_LIMIT) {
        Some((end, _)) => name.get(..end).map_or(name.clone(), Rc::from),
        None => name,
    }
}

/// What a name reads of the instances of one class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reads {
    /// A property that reads as the tree has it.
    Stored,
    /// A property that [`value_read`] gives, once [`refresh`] was called.
    WorkedOut,
    /// A method in the table the glue makes.
    Method,
    /// The child of that name, for an instance that has one.
    Child,
    /// Something else, which the function behind `index` finds out each time.
    Other,
}

/// What `key` reads of an instance, which is the same for every instance of its class. It
/// follows the function behind `index` step by step.
pub(crate) fn read_kind(s: &Shared, model: &DataModel, id: InstanceId, key: &str) -> Reads {
    let is_older = placewright_core::older_names::newer_name(model, id, key).is_some();
    if is_older
        || refused::of(model, id, key, "read").is_some()
        || matches!(key, "InstanceCount" | "MaxExtents")
    {
        return Reads::Other;
    }
    if scriptable(model, id, key).is_some() {
        return if worked_out::is_one(key) {
            Reads::WorkedOut
        } else {
            Reads::Stored
        };
    }
    if method_of(s, model, id, key).is_ok_and(|method| method.is_some()) {
        return Reads::Method;
    }
    let is_member = crate::remote::unreadable(model, id, key).is_some()
        || signal_named(model, id, key).is_some()
        || key == crate::playback::sound::WIRING_CHANGED;
    if is_member {
        Reads::Other
    } else {
        Reads::Child
    }
}

/// The properties scripts set most, by the class that has them, where a write sets the
/// property and does nothing else: none of what the function behind `newindex` looks at
/// besides has to do with any of them.
const PLAIN: [(&str, &[&str]); 11] = [
    (
        "BasePart",
        &["Transparency", "LocalTransparencyModifier", "Color", "Size"],
    ),
    ("Decal", &["Transparency", "Color3"]),
    (
        "Texture",
        &[
            "OffsetStudsU",
            "OffsetStudsV",
            "StudsPerTileU",
            "StudsPerTileV",
        ],
    ),
    ("SurfaceAppearance", &["Color"]),
    (
        "Atmosphere",
        &["Color", "Decay", "Density", "Glare", "Haze", "Offset"],
    ),
    ("Clouds", &["Color", "Cover", "Density"]),
    (
        "ColorCorrectionEffect",
        &["Brightness", "Contrast", "Saturation", "TintColor"],
    ),
    (
        "Lighting",
        &[
            "Ambient",
            "OutdoorAmbient",
            "Brightness",
            "FogColor",
            "ColorShift_Top",
            "ColorShift_Bottom",
        ],
    ),
    (
        "GuiObject",
        &[
            "Position",
            "Size",
            "AnchorPoint",
            "Rotation",
            "Visible",
            "BackgroundColor3",
            "BackgroundTransparency",
        ],
    ),
    ("ImageLabel", &["ImageColor3", "ImageTransparency"]),
    ("TextLabel", &["TextColor3", "TextTransparency"]),
];

/// Whether a write of a property does no more than set it, for a value that is of the
/// property's own type.
pub(crate) fn is_plain_write(model: &DataModel, id: InstanceId, key: &str) -> bool {
    let is_newest = placewright_core::older_names::newer_name(model, id, key).is_none();
    let mut plain = PLAIN.iter();
    is_newest
        && plain.any(|(class, names)| names.contains(&key) && model.is_a(id, class) == Ok(true))
}

/// Brings up to date what is worked out only when it is asked for.
pub(crate) fn refresh(s: &Shared, id: InstanceId, key: &str) {
    if crate::interface::gui::is_worked_out(key) {
        crate::interface::gui::refresh(s);
    }
    crate::characters::sensors::refresh(s, id, key);
    crate::playback::sound::refresh(s, id, key);
}

/// The value of a property the class has, as a script reads it.
pub(crate) fn value_read(
    s: &Shared,
    model: &DataModel,
    id: InstanceId,
    key: &str,
) -> mlua::Result<Value> {
    match worked_out::read(s, model, id, key) {
        Some(value) => Ok(value),
        None => or_fail(model.get(id, key)),
    }
}

/// The method of that name, if the instance's class has it.
fn method_of(
    s: &Shared,
    model: &DataModel,
    id: InstanceId,
    key: &str,
) -> mlua::Result<Option<LuaValue>> {
    let has_method = match (
        s.service_methods.has(model, id, key),
        crate::interface::input::has_class_method(model, id, key),
    ) {
        (Some(true), _) => true,
        (Some(false), has) => has.unwrap_or(false),
        (None, Some(has)) => has,
        (None, None) => {
            key != "GetService"
                || id == model.root()
                || model.is_a(id, "ServiceProvider") == Ok(true)
        }
    };
    let Some(methods) = s.methods.get().filter(|_| has_method) else {
        return Ok(None);
    };
    let method: LuaValue = methods.raw_get(key)?;
    Ok((!method.is_nil()).then_some(method))
}

fn optional(lua: &Lua, shared: &Shared, id: Option<InstanceId>) -> mlua::Result<LuaValue> {
    match id {
        Some(id) => shared.instance(lua, id),
        None => Ok(LuaValue::Nil),
    }
}

/// Adds the instance functions to the tables the glue wraps.
pub(crate) fn register(
    lua: &Lua,
    shared: &Rc<Shared>,
    raw: &Table,
    libraries: &Table,
) -> mlua::Result<()> {
    // Indexing: a property, then a method, a signal, a child by name.
    let s = shared.clone();
    raw.raw_set(
        "index",
        guard(lua, "index", move |lua, args| {
            let Some(id) = instance_of(args.get(0)) else {
                return fail("attempt to index a value that is not an Instance");
            };
            let key = &*newer_name(&s, id, key_text(args.get(1)));
            if let Some(why) = refused::of(&s.model.borrow(), id, key, "read") {
                return fail(why);
            }
            if s.parallel.is_now() {
                parallel::check_read(&s, id, key)?;
            }
            refresh(&s, id, key);
            if key == "InstanceCount" {
                crate::runtime::settings::count_instances(&s, id);
            }
            let model = s.model.borrow();
            if !model.contains(id) {
                return or_fail(Err(TreeError::StaleInstance));
            }
            // How far a terrain reaches is fixed, not a value the tree keeps.
            if key == "MaxExtents" && model.is_a(id, "Terrain").unwrap_or(false) {
                drop(model);
                return s.to_lua(lua, &crate::world::terrain::max_extents());
            }
            if scriptable(&model, id, key).is_some() {
                let value = value_read(&s, &model, id, key)?;
                drop(model);
                return s.to_lua(lua, &value);
            }
            if let Some(method) = method_of(&s, &model, id, key)? {
                return Ok(method);
            }
            if let Some(why) = crate::remote::unreadable(&model, id, key) {
                return fail(why);
            }
            if let Some(signal) = signal_named(&model, id, key) {
                if key == crate::instance::attributes::CHANGED {
                    drop(model);
                    crate::instance::attributes::watch(&s, id);
                } else if key == crate::interface::styles::RULES_CHANGED {
                    drop(model);
                    crate::interface::styles::watch(&s, id);
                }
                let signal = lua.create_userdata(SignalRef::new(&s, id, signal))?;
                return Ok(LuaValue::UserData(signal));
            }
            if let Some(child) = or_fail(model.find_first_child(id, key))? {
                drop(model);
                return s.instance(lua, child);
            }
            drop(model);
            match crate::runtime::settings::child(&s, id, key)? {
                Some(child) => s.instance(lua, child),
                None => unbuilt::read(lua, &s, id, key),
            }
        })?,
    )?;

    let s = shared.clone();
    raw.raw_set(
        "newindex",
        guard(lua, "newindex", move |lua, args| {
            let Some(id) = instance_of(args.get(0)) else {
                return fail("attempt to index a value that is not an Instance");
            };
            let key = newer_name(&s, id, key_text(args.get(1)));
            if let Some(why) = refused::of(&s.model.borrow(), id, &key, "write") {
                return fail(why);
            }
            if s.parallel.is_now() {
                parallel::check_write(&s, id, &key)?;
            }
            if crate::chat::is_message(&s.model.borrow(), id) {
                return or_fail(Err(TreeError::ReadOnly { property: key }));
            }
            if let Some(set) = crate::remote::set_callback(&s, id, &key, args.get(2)) {
                return set;
            }
            if key == "OnClose" && id == s.model.borrow().root() {
                return crate::runtime::closing::set_callback(&s, args.get(2));
            }
            let found = {
                let model = s.model.borrow();
                if !model.contains(id) {
                    return or_fail(Err(TreeError::StaleInstance));
                }
                scriptable(&model, id, &key).map(|expected| (expected, model.class_db().clone()))
            };
            let Some((expected, classes)) = found else {
                return Err(unbuilt::write(lua, &s, id, &key));
            };
            let given = args.get(2);
            if key == "Parent" && !given.is_nil() && instance_of(given).is_none() {
                return fail(format!(
                    "invalid argument #3 (Instance expected, got {})",
                    script_type_name(given)
                ));
            }
            // Nothing older names this one, so a script that gives an id as text is told.
            if given.is_string()
                && key == "VideoContent"
                && s.model.borrow().is_a(id, placewright_core::video::PLAYER) == Ok(true)
            {
                return fail(
                    "Unable to assign property VideoContent. Content expected, got string",
                );
            }
            // The tree is not borrowed here: a conversion may write to the output.
            let value = property_value(lua, &s, &classes, &key, &expected, given)?;
            // An attachment set by where it is in the world moves in its part.
            let placed = constraint::placed(&s.model.borrow(), id, &key, &value);
            let (key, value) = match placed {
                Some(frame) => ("CFrame".to_owned(), Value::CFrame(frame)),
                None => {
                    let model = s.model.borrow();
                    let other = effects::spread_set(&model, id, &key, &value)
                        .or_else(|| constraint::drag_turned(&model, id, &key, &value));
                    match other {
                        Some((name, value)) => (name.to_owned(), value),
                        None => (key, value),
                    }
                }
            };
            let value = match (value, &*key) {
                (Value::String(name), "Name") => Value::String(short_name(name)),
                (value, _) => {
                    let model = s.model.borrow();
                    value_objects::constrained(&model, id, &key, &value)
                        .or_else(|| sensor::constrained(&model, id, &key, &value))
                        .or_else(|| effects::constrained(&model, id, &key, &value))
                        .or_else(|| crate::playback::sound::constrained(&model, id, &key, &value))
                        .or_else(|| crate::playback::video::constrained(&model, id, &key, &value))
                        .unwrap_or(value)
                }
            };
            if key == "Parent" {
                let parent = match &value {
                    Value::Instance(parent) => *parent,
                    _ => None,
                };
                let moved = change_foretold(
                    &s,
                    |model| model.foretell_move(id, parent),
                    || s.model.borrow_mut().set(id, &key, value),
                );
                or_fail(moved)?;
                if parent.is_none() {
                    s.model.borrow_mut().leave_to_scripts(id);
                }
            } else if !crate::world::parts::set(&s, id, &key, &value)? {
                or_fail(signal::set(&s, id, &key, value))?;
                let mut model = s.model.borrow_mut();
                value_objects::limits_set(&mut model, id, &key);
                if key == "PrimaryPart" {
                    s.given_primary.borrow_mut().push(id);
                }
            }
            if crate::runtime::starting::is_setting(&key) {
                crate::runtime::starting::settings_written(&s, id);
            }
            crate::characters::was_set(&s, id, &key);
            crate::playback::animation::was_set(&s, id, &key);
            crate::playback::sound::was_set(&s, id, &key);
            crate::playback::video::was_set(&s, id, &key);
            crate::interface::was_set(&s, id, &key);
            crate::camera::was_set(&s, id, &key);
            flush_if_immediate(&s);
            Ok(())
        })?,
    )?;

    let methods = lua.create_table()?;
    let method =
        |name: &'static str,
         f: fn(&Lua, &Rc<Shared>, InstanceId, &Args) -> mlua::Result<LuaValue>| {
            let s = shared.clone();
            let function = guard(lua, name, move |lua, args| f(lua, &s, args.this()?, &args))?;
            methods.raw_set(name, function)
        };

    method("FindFirstChild", |lua, s, id, args| {
        let name = args.string(1)?;
        let recursive = matches!(args.get(2), LuaValue::Boolean(true));
        let model = s.model.borrow();
        let found = if recursive {
            let all = or_fail(model.descendants(id))?;
            all.into_iter()
                .find(|&d| model.name(d).is_ok_and(|n| *n == *name))
        } else {
            or_fail(model.find_first_child(id, &name))?
        };
        drop(model);
        optional(lua, s, found)
    })?;
    method("FindFirstChildOfClass", |lua, s, id, args| {
        let class = args.string(1)?;
        let found = or_fail(s.model.borrow().find_first_child_of_class(id, &class))?;
        optional(lua, s, found)
    })?;
    method("GetChildren", |lua, s, id, _| {
        let children = or_fail(s.model.borrow().children(id))?;
        instances(lua, s, &children).map(LuaValue::Table)
    })?;
    method("GetDescendants", |lua, s, id, _| {
        let descendants = or_fail(s.model.borrow().descendants(id))?;
        instances(lua, s, &descendants).map(LuaValue::Table)
    })?;
    method("IsA", |_, s, id, args| {
        let class = args.string(1)?;
        Ok(LuaValue::Boolean(or_fail(
            s.model.borrow().is_a(id, &class),
        )?))
    })?;
    method("IsDescendantOf", |_, s, id, args| {
        let is = match args.optional_instance(1)? {
            Some(ancestor) => or_fail(s.model.borrow().is_descendant_of(id, ancestor))?,
            None => false,
        };
        Ok(LuaValue::Boolean(is))
    })?;
    method("GetFullName", |lua, s, id, _| {
        let name = or_fail(s.model.borrow().full_name(id))?;
        Ok(LuaValue::String(lua.create_string(name)?))
    })?;
    method("Destroy", |_, s, id, _| {
        or_fail(destroy(s, id))?;
        crate::solid::destroyed(s, id);
        flush_if_immediate(s);
        Ok(LuaValue::Nil)
    })?;
    method("GetPropertyChangedSignal", |lua, s, id, args| {
        let name = args.string(1)?;
        if scriptable(&s.model.borrow(), id, &name).is_none() {
            return Err(unbuilt::no_property(lua, s, id, &name));
        }
        let signal = Signal::property_changed(name);
        Ok(LuaValue::UserData(
            lua.create_userdata(SignalRef::new(s, id, signal))?,
        ))
    })?;
    method("GetService", |lua, s, id, args| {
        let class = args.string(1)?;
        if let Some(service) = crate::runtime::settings::service(s, id, &class)? {
            return s.instance(lua, service);
        }
        let service = {
            let mut model = s.model.borrow_mut();
            if id != model.root() {
                return Err(not_a_member(&model, id, "GetService"));
            }
            // A class that exists and is not a service gives nil, not an error.
            let classes = model.class_db().clone();
            if classes.class(&class).is_some_and(|c| !c.tags().service) {
                return Ok(LuaValue::Nil);
            }
            let service = match model.create_service(&class) {
                Ok(service) => service,
                Err(error) => {
                    drop(model);
                    return Err(unbuilt::no_service(lua, s, &class, error));
                }
            };
            or_fail(crate::interface::core_gui::furnish(&mut model, service))?;
            service
        };
        flush_if_immediate(s);
        s.instance(lua, service)
    })?;
    raw.raw_set("methods", methods)?;

    // WaitForChild: returns `true, child` if the child is there. Otherwise it returns
    // `false` and arranges for the calling thread, which the glue then yields, to be
    // resumed with the child, or with nil when the timeout passes.
    let s = shared.clone();
    raw.raw_set(
        "wait_for_child",
        guard(lua, "WaitForChild", move |lua, args| {
            let id = args.this()?;
            let name = args.string(1)?;
            let timeout = match args.get(2) {
                LuaValue::Nil => None,
                _ => Some(args.number(2)?),
            };
            if let Some(child) = or_fail(s.model.borrow().find_first_child(id, &name))? {
                return Ok((true, s.instance(lua, child)?));
            }
            wait_for_child(lua, &s, id, name, timeout)?;
            Ok((false, LuaValue::Nil))
        })?,
    )?;

    let s = shared.clone();
    let new = guard(lua, "new", move |lua, args| {
        let class = args.string(0)?;
        let parent = args.optional_instance(1)?;
        let id = {
            let made = s.model.borrow_mut().create(&class);
            let id = made.map_err(|error| unbuilt::no_class(lua, &s, &class, error))?;
            let mut model = s.model.borrow_mut();
            if parent.is_some() {
                parallel::check_parent(&s)?;
                or_fail(model.set_parent(id, parent))?;
            }
            id
        };
        makers::note(lua, &s, id);
        flush_if_immediate(&s);
        s.give(lua, id)
    })?;
    let library = lua.create_table()?;
    library.raw_set("new", new)?;
    libraries.raw_set("Instance", library)
}

fn wait_for_child(
    lua: &Lua,
    shared: &Rc<Shared>,
    parent: InstanceId,
    name: String,
    timeout: Option<f64>,
) -> mlua::Result<()> {
    let thread = shared.waiting_thread(lua);
    let done = Rc::new(Cell::new(false));
    // To the signal of a child that comes, and of one that takes another name.
    let connections: Rc<Cell<Option<[ConnectionId; 2]>>> = Rc::default();
    let timer = Rc::new(Cell::new(None));

    let listener: Listener = {
        let (weak, thread, name) = (Rc::downgrade(shared), thread.clone(), name.clone());
        let (done, connections, timer) = (done.clone(), connections.clone(), timer.clone());
        Rc::new(move |args: &[Value]| {
            let (Some(shared), Some(Value::Instance(Some(child)))) = (weak.upgrade(), args.first())
            else {
                return;
            };
            let Some(lua) = shared.lua.try_upgrade() else {
                return;
            };
            let matches = shared
                .model
                .borrow()
                .name(*child)
                .is_ok_and(|n| *n == *name);
            if !matches || done.replace(true) {
                return;
            }
            for connection in connections.take().into_iter().flatten() {
                shared.model.borrow_mut().disconnect(connection);
            }
            if let Some(timer) = timer.take() {
                shared.scheduler.borrow_mut().cancel(timer);
            }
            match shared.instance(&lua, *child) {
                Ok(child) => {
                    shared.resume(&thread, vec![child]);
                }
                Err(error) => shared.report(&error),
            }
        })
    };
    let made = {
        let mut model = shared.model.borrow_mut();
        let renamed = Signal::named(CHILD_RENAMED);
        [
            or_fail(model.connect(parent, Signal::ChildAdded, listener.clone()))?,
            or_fail(model.connect(parent, renamed, listener))?,
        ]
    };
    connections.set(Some(made));
    for connection in made {
        shared.own_connection(shared.run_of_thread(&thread), connection);
    }

    let (seconds, action): (f64, HostAction) = match timeout {
        Some(seconds) => (
            seconds,
            Box::new(move |shared: &Rc<Shared>| {
                if done.replace(true) {
                    return;
                }
                for connection in connections.take().into_iter().flatten() {
                    shared.model.borrow_mut().disconnect(connection);
                }
                shared.resume(&thread, vec![LuaValue::Nil]);
            }),
        ),
        None => (
            INFINITE_YIELD_SECONDS,
            Box::new(move |shared: &Rc<Shared>| {
                if done.get() {
                    return;
                }
                let path = shared.model.borrow().full_name(parent).unwrap_or_default();
                shared.emit(
                    OutputLevel::Warn,
                    &format!("Infinite yield possible on '{path}:WaitForChild(\"{name}\")'"),
                );
            }),
        ),
    };
    let handle = shared.schedule(Task::Host(action), |scheduler, task| {
        scheduler.delay(seconds, task)
    });
    timer.set(Some(handle));
    Ok(())
}
