//! Attributes: the values of a script's own that an instance keeps by name.
//!
//! The tree holds an instance's attributes as one property, `Attributes`, the way a
//! place file and the wire carry them, and those of the types `rbx_types` does not know
//! as another, `AttributesMore`. A script sees them through these methods and
//! their own signals, never as a property. An attribute changed by the other side
//! arrives as a change of that property, and [`watch`] turns it into the signals.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_classdata::kept::{read_kept, write_kept, MORE_ATTRIBUTES};
use placewright_classdata::{convert, opaque, Record};
use placewright_core::value::{FontStyle, UDim};
use placewright_core::{DataModel, InstanceId, Listener, Signal, Value};
use rbx_types::{Attributes, BinaryString, ColorSequence, ColorSequenceKeypoint, EnumItem};
use rbx_types::{NumberRange, NumberSequence, NumberSequenceKeypoint, Variant};

use crate::runtime::call::{fail, guard, or_fail};
use crate::runtime::signal::{flush_if_immediate, SignalRef};
use crate::runtime::Shared;
use crate::values::region::variant;
use crate::values::{from_lua, script_type_name};

/// The property the attributes are kept in.
const PROPERTY: &str = "Attributes";

/// The signal that tells of any attribute.
pub(crate) const CHANGED: &str = "AttributeChanged";

/// The longest name, in characters.
const NAME_LIMIT: usize = 100;

/// The attributes, as last told, of each instance a script listens to.
#[derive(Default)]
pub(crate) struct AttributeState {
    told: RefCell<HashMap<InstanceId, All>>,
}

/// The attributes of the types that are kept apart, by name.
type More = Vec<(Rc<str>, Value)>;

/// Every attribute of an instance.
#[derive(Clone, Default)]
struct All {
    usual: Attributes,
    more: More,
}

impl All {
    fn of(model: &DataModel, id: InstanceId) -> All {
        All {
            usual: read(model, id).cloned().unwrap_or_default(),
            more: read_more(model, id),
        }
    }

    fn names(&self) -> impl Iterator<Item = &str> {
        let usual = self.usual.iter().map(|(name, _)| name.as_str());
        usual.chain(self.more.iter().map(|(name, _)| &**name))
    }

    fn is_as_in(&self, other: &All, name: &str) -> bool {
        self.usual.get(name) == other.usual.get(name)
            && one_of(&self.more, name) == one_of(&other.more, name)
    }
}

fn read_more(model: &DataModel, id: InstanceId) -> More {
    match model.set_value(id, MORE_ATTRIBUTES) {
        Ok(Some(Value::Bytes(bytes))) => read_kept(bytes).unwrap_or_default(),
        _ => More::new(),
    }
}

fn one_of<'a>(more: &'a More, name: &str) -> Option<&'a Value> {
    let found = more.iter().find(|(own, _)| **own == *name);
    found.map(|(_, value)| value)
}

/// Whether an attribute of this value is kept apart from the others.
fn is_apart(value: &Value) -> bool {
    matches!(value, Value::TweenInfo(_))
        || matches!(Record::of(value), Some(Record::Path2DControlPoint(_)))
}

fn read(model: &DataModel, id: InstanceId) -> Option<&Attributes> {
    match variant(model.set_value(id, PROPERTY).ok()??)? {
        Variant::Attributes(attributes) => Some(attributes),
        _ => None,
    }
}

/// The value of an instance's attribute.
pub(crate) fn value(model: &DataModel, id: InstanceId, name: &str) -> Option<Value> {
    if let Some(value) = read(model, id).and_then(|all| all.get(name)) {
        return Some(to_value(value));
    }
    one_of(&read_more(model, id), name).cloned()
}

/// The signal of one attribute. A script cannot make a signal of this name in another
/// way, because no event has a space in its name.
fn signal_of(name: &str) -> Signal {
    Signal::named(format!("Attribute {name}"))
}

fn tell(model: &mut DataModel, id: InstanceId, name: &str) {
    let _ = model.fire(id, &Signal::named(CHANGED), &[Value::string(name)]);
    let _ = model.fire(id, &signal_of(name), &[]);
}

/// From now on the attribute signals of the instance fire for a change that does not
/// come from `SetAttribute` here too, as one from the server.
pub(crate) fn watch(shared: &Rc<Shared>, id: InstanceId) {
    let mut told = shared.attributes.told.borrow_mut();
    if told.contains_key(&id) {
        return;
    }
    let mut model = shared.model.borrow_mut();
    told.insert(id, All::of(&model, id));
    let weak = Rc::downgrade(shared);
    let listener: Listener = Rc::new(move |_: &[Value]| {
        if let Some(shared) = weak.upgrade() {
            compare(&shared, id);
        }
    });
    for property in [PROPERTY, MORE_ATTRIBUTES] {
        let _ = model.connect(id, Signal::property_changed(property), listener.clone());
    }
}

/// Tells of each attribute that is not as it was last told, by name.
fn compare(shared: &Shared, id: InstanceId) {
    let mut model = shared.model.borrow_mut();
    let now = All::of(&model, id);
    let before = shared.attributes.told.borrow_mut().insert(id, now.clone());
    let before = before.unwrap_or_default();
    let names = now.names().chain(before.names());
    let mut changed: Vec<&str> = names.filter(|name| !now.is_as_in(&before, name)).collect();
    changed.sort();
    changed.dedup();
    for name in changed {
        tell(&mut model, id, name);
    }
}

fn check_name(name: &str) -> mlua::Result<()> {
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '/' | '_');
    if name.is_empty() || !name.chars().all(allowed) {
        return fail(
            "Attribute names can only contain letters, digits, periods, hyphens, slashes \
             and underscores, and cannot be empty",
        );
    }
    if name.chars().count() > NAME_LIMIT {
        return fail("Attribute names cannot be longer than 100 characters");
    }
    if name.starts_with("RBX") {
        return fail("Attribute names cannot start with RBX");
    }
    Ok(())
}

fn udim(u: UDim) -> rbx_types::UDim {
    rbx_types::UDim::new(u.scale, u.offset)
}

/// A value as a place file keeps it in an attribute, or `None` if no attribute can hold
/// a value of its type.
pub(crate) fn to_variant(value: &Value) -> Option<Variant> {
    let vector2 = |v: [f32; 2]| rbx_types::Vector2::new(v[0], v[1]);
    let vector3 = |v: [f32; 3]| rbx_types::Vector3::new(v[0], v[1], v[2]);
    let color = |c: [f32; 3]| rbx_types::Color3::new(c[0], c[1], c[2]);
    Some(match value {
        Value::Bool(b) => Variant::Bool(*b),
        Value::Number(n) => Variant::Float64(*n),
        // A file keeps text as bytes, so that is how it is kept here too.
        Value::String(text) => Variant::BinaryString(BinaryString::from(text.as_bytes())),
        Value::Bytes(bytes) => Variant::BinaryString(BinaryString::from(&bytes[..])),
        Value::Vector2(v) => Variant::Vector2(vector2(*v)),
        Value::Vector3(v) => Variant::Vector3(vector3(*v)),
        Value::Color3(c) => Variant::Color3(color(*c)),
        Value::UDim(u) => Variant::UDim(udim(*u)),
        Value::UDim2(u) => Variant::UDim2(rbx_types::UDim2::new(udim(u.x), udim(u.y))),
        Value::Rect(r) => Variant::Rect(rbx_types::Rect::new(vector2(r.min), vector2(r.max))),
        Value::NumberRange(r) => Variant::NumberRange(NumberRange::new(r.min, r.max)),
        Value::CFrame(frame) => {
            let [x, y, z] = frame.rotation.map(vector3);
            Variant::CFrame(rbx_types::CFrame::new(
                vector3(frame.position),
                rbx_types::Matrix3::new(x, y, z),
            ))
        }
        Value::NumberSequence(points) => Variant::NumberSequence(NumberSequence {
            keypoints: points
                .iter()
                .map(|k| NumberSequenceKeypoint::new(k.time, k.value, k.envelope))
                .collect(),
        }),
        Value::ColorSequence(points) => Variant::ColorSequence(ColorSequence {
            keypoints: points
                .iter()
                .map(|k| ColorSequenceKeypoint::new(k.time, color(k.color)))
                .collect(),
        }),
        Value::Font(font) => Variant::Font(rbx_types::Font::new(
            &font.family,
            rbx_types::FontWeight::from_u16(font.weight).unwrap_or_default(),
            match font.style {
                FontStyle::Normal => rbx_types::FontStyle::Normal,
                FontStyle::Italic => rbx_types::FontStyle::Italic,
            },
        )),
        Value::Enum(item) => Variant::EnumItem(EnumItem {
            ty: item.enum_name.to_string(),
            value: item.value,
        }),
        other => match variant(other) {
            Some(color @ Variant::BrickColor(_)) => color.clone(),
            _ => return None,
        },
    })
}

fn to_value(variant: &Variant) -> Value {
    convert(variant, None, &|_| None)
}

/// A value to be set, by where it is kept.
enum Kind {
    Usual(Variant),
    Apart(Value),
}

fn set(shared: &Shared, id: InstanceId, name: &str, value: &LuaValue) -> mlua::Result<()> {
    check_name(name)?;
    let value = match from_lua(value) {
        Ok(Value::Nil) => None,
        Ok(given) if is_apart(&given) => Some(Kind::Apart(given)),
        given => match given.ok().as_ref().and_then(to_variant) {
            Some(value) => Some(Kind::Usual(value)),
            None => {
                return fail(format!(
                    "{} is not a supported attribute type",
                    script_type_name(value)
                ))
            }
        },
    };
    let mut model = shared.model.borrow_mut();
    let before = All::of(&model, id);
    let mut now = before.clone();
    now.usual.remove(name);
    now.more.retain(|(own, _)| **own != *name);
    match value {
        Some(Kind::Usual(value)) => {
            now.usual.insert(name.to_owned(), value);
        }
        Some(Kind::Apart(value)) => now.more.push((name.into(), value)),
        None => {}
    }
    if now.is_as_in(&before, name) {
        return Ok(());
    }
    if let Some(told) = shared.attributes.told.borrow_mut().get_mut(&id) {
        *told = now.clone();
    }
    if now.usual != before.usual {
        let value = opaque(&Variant::Attributes(now.usual));
        or_fail(model.set_unchecked_quietly(id, PROPERTY, value))?;
    }
    if one_of(&now.more, name) != one_of(&before.more, name) {
        let value = Value::Bytes(write_kept(&now.more).into());
        or_fail(model.set_unchecked_quietly(id, MORE_ATTRIBUTES, value))?;
    }
    tell(&mut model, id, name);
    Ok(())
}

/// Adds the attribute methods to the method table the glue wraps.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;

    let s = shared.clone();
    methods.raw_set(
        "GetAttribute",
        guard(lua, "GetAttribute", move |lua, args| {
            let (id, name) = (args.this()?, args.string(1)?);
            let value = value(&s.model.borrow(), id, &name);
            s.to_lua(lua, &value.unwrap_or(Value::Nil))
        })?,
    )?;

    let s = shared.clone();
    methods.raw_set(
        "GetAttributes",
        guard(lua, "GetAttributes", move |lua, args| {
            let id = args.this()?;
            let all = All::of(&s.model.borrow(), id);
            let usual = all.usual.iter();
            let usual = usual.map(|(name, value)| (name.as_str().into(), to_value(value)));
            let all: More = usual.chain(all.more.clone()).collect();
            let table = lua.create_table()?;
            for (name, value) in &all {
                table.raw_set(&**name, s.to_lua(lua, value)?)?;
            }
            Ok(table)
        })?,
    )?;

    let s = shared.clone();
    methods.raw_set(
        "SetAttribute",
        guard(lua, "SetAttribute", move |_, args| {
            let (id, name) = (args.this()?, args.string(1)?);
            set(&s, id, &name, args.get(2))?;
            flush_if_immediate(&s);
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    methods.raw_set(
        "GetAttributeChangedSignal",
        guard(lua, "GetAttributeChangedSignal", move |lua, args| {
            let (id, name) = (args.this()?, args.string(1)?);
            watch(&s, id);
            let signal = signal_of(&name);
            lua.create_userdata(SignalRef { id, signal })
        })?,
    )
}
