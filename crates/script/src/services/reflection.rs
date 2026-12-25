//! `ReflectionService`: what classes there are and what their members are, answered from the
//! table of the script API in `placewright_classdata::api`.

use std::rc::Rc;

use mlua::{IntoLua, Lua, MultiValue, Table, Value as LuaValue};
use placewright_classdata::api::{
    api, ApiClass, ApiEvent, ApiMethod, ApiParameter, ApiProperty, ApiType, Obtained,
};
use placewright_core::value::CFrame;
use placewright_core::{EnumKey, InstanceId, Value};
use rbx_types::Variant;

use crate::runtime::call::{cannot_cast, fail, instance_of, missing, Args};
use crate::runtime::services::{one, Does, ServiceMethod};
use crate::runtime::Shared;
use crate::values::region::variant;
use crate::values::small_types::{capabilities_value, current_capabilities};
use crate::values::{from_lua, script_type_name};
use crate::world::params::new_params;

const SERVICE: &str = "ReflectionService";

pub(super) const METHODS: &[ServiceMethod] = &[
    (SERVICE, "GetClass", Does::Answers(get_class)),
    (SERVICE, "GetClasses", Does::Answers(get_classes)),
    (
        SERVICE,
        "GetPropertiesOfClass",
        Does::Answers(get_properties),
    ),
    (SERVICE, "GetMethodsOfClass", Does::Answers(get_methods)),
    (SERVICE, "GetEventsOfClass", Does::Answers(get_events)),
];

/// What a call asks for.
struct Filter {
    /// The capabilities that count as held.
    security: u64,
    is_a: Option<String>,
    without_display: bool,
    without_inherited: bool,
    without_ephemeral: bool,
}

impl Filter {
    /// The filter at `index`. `of` is what the engine calls its kind, and `has` the fields
    /// that kind has beside `Security` and `ExcludeDisplay`.
    fn read(args: &Args, index: usize, of: &str, has: &[&str]) -> mlua::Result<Filter> {
        let mut filter = Filter {
            security: current_capabilities(),
            is_a: None,
            without_display: false,
            without_inherited: false,
            without_ephemeral: false,
        };
        let table = match args.get(index) {
            LuaValue::Nil => return Ok(filter),
            LuaValue::Table(table) if table.raw_len() == 0 => table,
            LuaValue::Table(_) => return fail("Unable to cast Array to Dictionary"),
            other => return cannot_cast(other, "Dictionary"),
        };
        let wrong = |field: &str, kind: &str| {
            fail(format!(
                "{of}'s {field} field is expected to be type {kind}"
            ))
        };
        let flag = |field: &str| match table.raw_get(field)? {
            LuaValue::Nil => Ok(false),
            LuaValue::Boolean(on) => Ok(on),
            _ => wrong(field, "bool"),
        };
        match table.raw_get("Security")? {
            LuaValue::Nil => {}
            given => match from_lua(&given).ok().as_ref().and_then(variant) {
                Some(Variant::SecurityCapabilities(held)) => filter.security = held.bits(),
                _ => return wrong("Security", "SecurityCapabilities").map(|()| filter),
            },
        }
        filter.without_display = flag("ExcludeDisplay")?;
        if has.contains(&"IsA") {
            filter.is_a = match table.raw_get("IsA")? {
                LuaValue::Nil => None,
                LuaValue::String(name) => Some(name.to_string_lossy()),
                _ => return wrong("IsA", "string").map(|()| filter),
            };
        }
        if has.contains(&"ExcludeInherited") {
            filter.without_inherited = flag("ExcludeInherited")?;
        }
        if has.contains(&"ExcludeEphemeral") {
            filter.without_ephemeral = flag("ExcludeEphemeral")?;
        }
        Ok(filter)
    }

    /// Whether these capabilities are held. None are those nothing has.
    fn holds(&self, needs: Option<u64>) -> bool {
        needs.is_some_and(|needs| self.security & needs == needs)
    }

    fn tells_of(&self, class: &ApiClass) -> bool {
        let is_a = self
            .is_a
            .as_ref()
            .is_none_or(|above| api().chain(class.name).any(|c| c.name == above));
        is_a && self.holds(Some(class.needs))
    }

    /// The class and its superclasses, or the class alone.
    fn chain(&self, class: &ApiClass) -> impl Iterator<Item = &'static ApiClass> {
        let most = if self.without_inherited { 1 } else { usize::MAX };
        api().chain(class.name).take(most)
    }
}

/// The class an argument names. An instance stands for its own.
fn named(shared: &Shared, args: &Args) -> mlua::Result<Option<&'static ApiClass>> {
    let name = match args.get(1) {
        // Counted with the instance, as the engine does here.
        LuaValue::Nil => return missing(2),
        LuaValue::String(name) => name.to_string_lossy(),
        other => match instance_of(other) {
            Some(id) => {
                let model = shared.model.borrow();
                model.class_name(id).map(str::to_owned).unwrap_or_default()
            }
            None => return Ok(None),
        },
    };
    Ok(api().class(&name))
}

/// A table no script can change.
fn frozen(table: Table) -> Table {
    table.set_readonly(true);
    table
}

fn list<T>(
    lua: &Lua,
    all: impl IntoIterator<Item = T>,
    mut make: impl FnMut(T) -> mlua::Result<Table>,
) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    for item in all {
        table.raw_push(make(item)?)?;
    }
    Ok(frozen(table))
}

/// Builds what is told, for one filter.
struct Teller<'a> {
    lua: &'a Lua,
    shared: &'a Shared,
    filter: &'a Filter,
}

impl Teller<'_> {
    /// The capabilities by what they let a script do, leaving out what the filter's lack.
    fn permits(&self, all: &[(&str, Option<u64>)]) -> mlua::Result<Table> {
        let table = self.lua.create_table()?;
        for (does, needs) in all {
            if let Some(bits) = needs.filter(|_| self.filter.holds(*needs)) {
                let value = self.shared.to_lua(self.lua, &capabilities_value(bits))?;
                table.raw_set(*does, value)?;
            }
        }
        Ok(frozen(table))
    }

    fn display(
        &self,
        on: &Table,
        category: Option<&str>,
        message: Option<&str>,
    ) -> mlua::Result<()> {
        if self.filter.without_display {
            return Ok(());
        }
        let table = self.lua.create_table()?;
        table.raw_set("Category", category)?;
        table.raw_set("DeprecationMessage", message)?;
        on.raw_set("Display", frozen(table))
    }

    fn kind(&self, kind: &ApiType) -> mlua::Result<Table> {
        let table = self.lua.create_table()?;
        table.raw_set("EngineType", kind.engine)?;
        table.raw_set("ScriptType", kind.script)?;
        let of = if kind.engine == "Enum" {
            "EnumType"
        } else {
            "InstanceType"
        };
        table.raw_set(of, kind.detail)?;
        Ok(frozen(table))
    }

    /// What a parameter is when it is left out.
    fn default(&self, kind: &ApiType, text: &str) -> mlua::Result<LuaValue> {
        let number = || text.parse::<f64>().unwrap_or_default();
        let value = match kind.engine {
            "ValueTable" | "ValueArray" | "Instances" => {
                return Ok(LuaValue::Table(frozen(self.lua.create_table()?)))
            }
            "RaycastParams" | "OverlapParams" => {
                return new_params(self.lua, kind.engine == "OverlapParams")
            }
            "string" => return text.into_lua(self.lua),
            "bool" => return Ok(LuaValue::Boolean(text == "true")),
            "float" => return Ok(LuaValue::Number(f64::from(number() as f32))),
            "int" | "int64" | "double" => return Ok(LuaValue::Number(number())),
            "Vector2" => Value::Vector2([0.0; 2]),
            "Vector3" => Value::Vector3([0.0; 3]),
            "CoordinateFrame" => Value::CFrame(CFrame::IDENTITY),
            "Enum" => {
                let item = {
                    let model = self.shared.model.borrow();
                    let of = kind.detail.unwrap_or_default();
                    model.class_db().enum_item(of, EnumKey::Name(text))
                };
                match item {
                    Some(item) => Value::Enum(item),
                    None => return Ok(LuaValue::Nil),
                }
            }
            // Of a type no script here can hold.
            _ => return Ok(LuaValue::Nil),
        };
        self.shared.to_lua(self.lua, &value)
    }

    fn parameters(&self, all: &[ApiParameter]) -> mlua::Result<Table> {
        list(self.lua, all, |given| {
            let table = self.lua.create_table()?;
            table.raw_set("Name", given.name)?;
            table.raw_set("Type", self.kind(&given.kind)?)?;
            if let Some(default) = given.default {
                table.raw_set("DefaultValue", self.default(&given.kind, default)?)?;
            }
            Ok(frozen(table))
        })
    }

    fn class(&self, class: &ApiClass) -> mlua::Result<Table> {
        let table = self.lua.create_table()?;
        table.raw_set("Name", class.name)?;
        table.raw_set("Superclass", class.superclass)?;
        // Studio leaves out the two that say nothing.
        table.raw_set("Serialized", class.serialized.then_some(true))?;
        if !class.subclasses.is_empty() {
            let below = self.lua.create_sequence_from(class.subclasses.iter().copied())?;
            table.raw_set("Subclasses", frozen(below))?;
        }
        self.display(&table, Some("General"), class.message.as_deref())?;
        let needs = Some(class.needs);
        let permits = match class.obtained {
            Obtained::New => self.permits(&[("New", needs)]),
            Obtained::Service => self.permits(&[("GetService", needs)]),
            Obtained::Neither => self.permits(&[]),
        };
        table.raw_set("Permits", permits?)?;
        Ok(frozen(table))
    }

    fn property(&self, owner: &str, property: &ApiProperty) -> mlua::Result<Table> {
        let table = self.lua.create_table()?;
        table.raw_set("Name", property.name)?;
        table.raw_set("Owner", owner)?;
        table.raw_set("Serialized", property.serialized)?;
        table.raw_set("Type", self.kind(&property.kind)?)?;
        if let Some(content) = property.content {
            let item = {
                let model = self.shared.model.borrow();
                let classes = model.class_db();
                classes.enum_item("AssetType", EnumKey::Name(content))
            };
            if let Some(item) = item {
                let item = self.shared.to_lua(self.lua, &Value::Enum(item))?;
                table.raw_set("ContentType", item)?;
            }
        }
        self.display(&table, Some(property.category), property.message.as_deref())?;
        let permits = self.permits(&[
            ("Read", property.read),
            ("ReadParallel", property.read_parallel),
            ("Write", property.write),
        ])?;
        table.raw_set("Permits", permits)?;
        Ok(frozen(table))
    }

    fn method(&self, owner: &str, method: &ApiMethod) -> mlua::Result<Table> {
        let table = self.lua.create_table()?;
        table.raw_set("Name", method.name)?;
        table.raw_set("Owner", owner)?;
        table.raw_set("Parameters", self.parameters(&method.parameters)?)?;
        table.raw_set("ReturnType", self.kind(&method.gives)?)?;
        let state = if method.ephemeral {
            "Ephemeral"
        } else {
            "Stable"
        };
        table.raw_set("ReleaseState", state)?;
        self.display(&table, None, method.message.as_deref())?;
        let permits = self.permits(&[
            ("Call", method.call),
            ("CallParallel", method.call_parallel),
        ])?;
        table.raw_set("Permits", permits)?;
        Ok(frozen(table))
    }

    fn event(&self, owner: &str, event: &ApiEvent) -> mlua::Result<Table> {
        let table = self.lua.create_table()?;
        table.raw_set("Name", event.name)?;
        table.raw_set("Owner", owner)?;
        table.raw_set("Parameters", self.parameters(&event.parameters)?)?;
        self.display(&table, None, event.message.as_deref())?;
        table.raw_set("Permits", self.permits(&[("Listen", event.listen)])?)?;
        Ok(frozen(table))
    }
}

/// The filter of the two methods that tell of classes.
fn class_filter(args: &Args, index: usize) -> mlua::Result<Filter> {
    Filter::read(args, index, "ReflectionClassFilter", &["IsA"])
}

fn get_class(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let class = named(shared, args)?;
    let filter = &class_filter(args, 2)?;
    let teller = Teller {
        lua,
        shared,
        filter,
    };
    match class.filter(|class| filter.tells_of(class)) {
        Some(class) => one(lua, teller.class(class)?),
        None => one(lua, LuaValue::Nil),
    }
}

fn get_classes(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let filter = &class_filter(args, 1)?;
    let teller = Teller {
        lua,
        shared,
        filter,
    };
    let told = api().classes().filter(|class| filter.tells_of(class));
    one(lua, list(lua, told, |class| teller.class(class))?)
}

/// Answers with the members of a class that `make` lists, or nil where there is no class.
fn members(
    lua: &Lua,
    shared: &Shared,
    args: &Args,
    make: impl FnOnce(&Teller, &ApiClass) -> mlua::Result<Table>,
) -> mlua::Result<MultiValue> {
    let class = named(shared, args)?;
    let has = &["ExcludeInherited", "ExcludeEphemeral"];
    let filter = &Filter::read(args, 2, "ReflectionMemberFilter", has)?;
    let teller = Teller {
        lua,
        shared,
        filter,
    };
    match class.filter(|class| filter.tells_of(class)) {
        Some(class) => one(lua, make(&teller, class)?),
        None => one(lua, LuaValue::Nil),
    }
}

fn get_properties(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    members(lua, shared, args, |teller, class| {
        let filter = teller.filter;
        let all = filter.chain(class).flat_map(|class| {
            let told = class.properties.iter();
            let told = told.filter(|property| filter.holds(property.needs));
            told.map(|property| (class.name, property))
        });
        list(lua, all, |(owner, property)| {
            teller.property(owner, property)
        })
    })
}

fn get_methods(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    members(lua, shared, args, |teller, class| {
        let filter = teller.filter;
        let own = |class: &'static ApiClass, all: &'static [ApiMethod]| {
            all.iter().map(|method| (class.name, method))
        };
        // Those that yield come after all the others, a superclass's among them.
        let all = filter
            .chain(class)
            .flat_map(|class| own(class, &class.methods))
            .chain(
                filter
                    .chain(class)
                    .flat_map(|class| own(class, &class.waiting)),
            )
            .filter(|(_, method)| !(filter.without_ephemeral && method.ephemeral));
        list(lua, all, |(owner, method)| teller.method(owner, method))
    })
}

fn get_events(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    members(lua, shared, args, |teller, class| {
        let all = teller
            .filter
            .chain(class)
            .flat_map(|class| class.events.iter().map(|event| (class.name, event)));
        list(lua, all, |(owner, event)| teller.event(owner, event))
    })
}
