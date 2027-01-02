//! Copying a script's arguments, as every remote and bindable does: tables are copied,
//! without their metatables, and what a table may hold follows Roblox's rules.
//!
//! - A table with something at 1 is a list: what it holds from there on, and nothing
//!   under any other key.
//! - Any other table keeps every key, as text.
//! - A table that holds itself is an error.

use std::ffi::c_void;
use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::made::{self, Made};
use placewright_core::remote::{Argument, Carried, RemoteLeaf, MOST_DEPTH, MOST_VALUES};
use placewright_core::value::OtherValue;
use placewright_core::{DataModel, EnumKey, InstanceId, Value};

use crate::runtime::call::{fail, instance_of};
use crate::runtime::collecting::Keep;
use crate::runtime::Shared;
use crate::values::{from_lua, EnumRef};
use crate::world::params::ResultRef;

/// The arguments of one event, as the runtime queues them for its listeners: each
/// listener is given tables of its own.
pub(crate) enum Arguments {
    /// What stays in this runtime. Functions and threads cross as they are between the
    /// scripts of one actor, and between those outside every actor; to any other they are
    /// nil.
    Local {
        args: Vec<Carried<LuaValue>>,
        /// The actor whose script sent them.
        from: Option<InstanceId>,
    },
    /// What came from the other side, after the player it came from.
    Remote {
        player: Option<InstanceId>,
        args: Vec<Argument>,
    },
}

/// Each event's arguments are its own, even when another's say the same.
impl PartialEq for Arguments {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}

/// The type name of the one value that stands for a list of [`Arguments`].
const ARGUMENTS: &str = "Arguments";

impl Arguments {
    /// The value a signal is fired with; [`expand`] gives the listener the arguments.
    pub(crate) fn into_value(self) -> Value {
        Value::Other(OtherValue::new(ARGUMENTS, self))
    }

    /// About how many bytes the arguments from the other side take.
    pub(crate) fn weight(&self) -> usize {
        match self {
            Arguments::Local { .. } => 0,
            Arguments::Remote { args, .. } => args.iter().map(Argument::weight).sum(),
        }
    }

    /// The player they came from, if they came from one.
    pub(super) fn player(&self) -> Option<InstanceId> {
        match self {
            Arguments::Local { .. } => None,
            Arguments::Remote { player, .. } => *player,
        }
    }

    /// Holds what the arguments from the other side name, while they wait.
    pub(super) fn keep(&self, shared: &Shared) -> Vec<Keep> {
        let Arguments::Remote { player, args } = self else {
            return Vec::new();
        };
        let mut all: Vec<InstanceId> = player.iter().copied().collect();
        args.iter().for_each(|arg| arg.instances(&mut all));
        all.into_iter().map(|id| shared.keep(id)).collect()
    }

    /// Copies arguments that stay in this runtime, from the script that runs now.
    pub(crate) fn local(shared: &Shared, lua: &Lua, values: &[LuaValue]) -> mlua::Result<Self> {
        let from = shared.running.current_actor();
        Self::local_from(shared, lua, values, from)
    }

    /// The same for a message to an actor, in which no function goes, not even to the
    /// actor it is of.
    pub(crate) fn message(shared: &Shared, lua: &Lua, values: &[LuaValue]) -> mlua::Result<Self> {
        let from = shared.running.current_actor();
        let args = carry_all(shared, lua, values, &|value| match value {
            LuaValue::Function(_) | LuaValue::Thread(_) => None,
            value => Some(value.clone()),
        })?;
        Ok(Arguments::Local { args, from })
    }

    /// The same, from a script of the actor `from`.
    pub(crate) fn local_from(
        shared: &Shared,
        lua: &Lua,
        values: &[LuaValue],
        from: Option<InstanceId>,
    ) -> mlua::Result<Self> {
        let args = carry_all(shared, lua, values, &|value| Some(value.clone()))?;
        Ok(Arguments::Local { args, from })
    }

    /// The arguments for a script of the actor `to`.
    pub(crate) fn to_lua(
        &self,
        shared: &Shared,
        lua: &Lua,
        to: Option<InstanceId>,
    ) -> mlua::Result<Vec<LuaValue>> {
        match self {
            Arguments::Local { args, from } => {
                let leaf = |leaf: &LuaValue| {
                    Ok(match leaf {
                        LuaValue::Function(_) | LuaValue::Thread(_) if *from != to => LuaValue::Nil,
                        LuaValue::Buffer(bytes) => {
                            LuaValue::Buffer(lua.create_buffer(bytes.to_vec())?)
                        }
                        leaf => leaf.clone(),
                    })
                };
                args.iter().map(|arg| uncarry(lua, arg, &leaf)).collect()
            }
            Arguments::Remote { player, args } => {
                let mut all = Vec::with_capacity(args.len() + 1);
                if let Some(player) = player {
                    all.push(shared.instance(lua, *player)?);
                }
                for arg in args {
                    all.push(uncarry(lua, arg, &|leaf| arrived(shared, lua, leaf))?);
                }
                Ok(all)
            }
        }
    }
}

/// What a listener is called with, for the values its signal was fired with. `to` is the
/// actor the listener is of.
pub(crate) fn expand(
    shared: &Shared,
    lua: &Lua,
    values: &[Value],
    to: Option<InstanceId>,
) -> mlua::Result<Vec<LuaValue>> {
    if let [Value::Other(only)] = values {
        if let Some(arguments) = only.payload::<Arguments>() {
            return arguments.to_lua(shared, lua, to);
        }
    }
    values
        .iter()
        .map(|value| shared.to_lua(lua, value))
        .collect()
}

/// Copies arguments for the other side. What has no meaning there, such as a function
/// or a thread, becomes nil.
pub(crate) fn remote(
    shared: &Shared,
    lua: &Lua,
    values: &[LuaValue],
) -> mlua::Result<Vec<Argument>> {
    carry_all(shared, lua, values, &leaf_of)
}

/// What a value that is no table crosses as, if it can.
fn leaf_of(value: &LuaValue) -> Option<RemoteLeaf> {
    match value {
        LuaValue::Buffer(buffer) => Some(RemoteLeaf::Buffer(buffer.to_vec().into())),
        LuaValue::UserData(data) if data.is::<EnumRef>() => {
            let of = data.borrow::<EnumRef>().ok()?;
            Some(RemoteLeaf::Enum(of.0.clone()))
        }
        value => match from_lua(value) {
            Ok(Value::Nil | Value::TweenInfo(_)) | Err(_) => None,
            Ok(value) if ResultRef::of(&value).is_some() => None,
            Ok(value) => Some(RemoteLeaf::Value(value)),
        },
    }
}

/// Copies a value for another server, where nothing of this one is: with an instance, a
/// function or the like left out, and the types of what was.
pub(crate) fn between_servers(
    shared: &Shared,
    lua: &Lua,
    value: &LuaValue,
) -> mlua::Result<(Argument, Vec<String>)> {
    let removed = std::cell::RefCell::new(Vec::new());
    let leaf = |value: &LuaValue| {
        let kept =
            leaf_of(value).filter(|leaf| !matches!(leaf, RemoteLeaf::Value(Value::Instance(_))));
        if kept.is_none() && !value.is_nil() {
            removed
                .borrow_mut()
                .push(crate::values::script_type_name(value).to_string());
        }
        kept
    };
    let mut copied = carry_all(shared, lua, std::slice::from_ref(value), &leaf)?;
    let copied = copied.pop().unwrap_or(Carried::Nil);
    Ok((copied, removed.into_inner()))
}

/// A script's own copy of what came from another server.
pub(crate) fn copy(shared: &Shared, lua: &Lua, value: &Argument) -> mlua::Result<LuaValue> {
    uncarry(lua, value, &|leaf| arrived(shared, lua, leaf))
}

/// One copy under way.
struct Walk<'a, L> {
    shared: &'a Shared,
    lua: &'a Lua,
    leaf: &'a dyn Fn(&LuaValue) -> Option<L>,
    /// The tables being copied, outermost first.
    inside: Vec<*const c_void>,
    values: usize,
}

fn carry_all<L>(
    shared: &Shared,
    lua: &Lua,
    values: &[LuaValue],
    leaf: &dyn Fn(&LuaValue) -> Option<L>,
) -> mlua::Result<Vec<Carried<L>>> {
    let mut walk = Walk {
        shared,
        lua,
        leaf,
        inside: Vec::new(),
        values: 0,
    };
    values.iter().map(|value| walk.carry(value)).collect()
}

impl<L> Walk<'_, L> {
    fn carry(&mut self, value: &LuaValue) -> mlua::Result<Carried<L>> {
        self.values += 1;
        if self.values > MOST_VALUES {
            return fail(format!("the arguments hold more than {MOST_VALUES} values"));
        }
        let LuaValue::Table(table) = value else {
            return Ok((self.leaf)(value).map_or(Carried::Nil, Carried::Leaf));
        };
        let address = table.to_pointer();
        if self.inside.contains(&address) {
            return fail("tables cannot be cyclic");
        }
        if self.inside.len() >= MOST_DEPTH {
            return fail(format!("tables cannot nest deeper than {MOST_DEPTH}"));
        }
        self.inside.push(address);
        let carried = self.table(table);
        self.inside.pop();
        carried
    }

    fn table(&mut self, table: &Table) -> mlua::Result<Carried<L>> {
        let length = table.raw_len();
        if length > 0 {
            let mut list = Vec::new();
            for index in 1..=length {
                list.push(self.carry(&table.raw_get::<LuaValue>(index)?)?);
            }
            return Ok(Carried::Array(list));
        }
        let mut map = Vec::new();
        for pair in table.pairs::<LuaValue, LuaValue>() {
            let (key, value) = pair?;
            match self.carry(&value)? {
                Carried::Nil => {}
                carried => map.push((self.key(&key)?, carried)),
            }
        }
        Ok(Carried::Map(map))
    }

    /// A table's key as text.
    fn key(&self, key: &LuaValue) -> mlua::Result<Rc<[u8]>> {
        if let Some(id) = instance_of(key) {
            let model = self.shared.model.borrow();
            let name = model.name(id).unwrap_or_default();
            return Ok(format!("<Instance> ({name})").into_bytes().into());
        }
        Ok(match key {
            LuaValue::String(text) => Rc::from(&*text.as_bytes()),
            LuaValue::Integer(_) | LuaValue::Number(_) => {
                let text = self.lua.coerce_string(key.clone())?;
                text.map_or_else(|| Rc::from([]), |text| Rc::from(&*text.as_bytes()))
            }
            LuaValue::Boolean(flag) => flag.to_string().into_bytes().into(),
            LuaValue::UserData(_) => {
                let text: mlua::LuaString = self.shared.tostring.call(key)?;
                Rc::from(&*text.as_bytes())
            }
            other => format!("{}: {:p}", other.type_name(), other.to_pointer())
                .into_bytes()
                .into(),
        })
    }
}

/// A script's own copy of what was carried.
fn uncarry<L>(
    lua: &Lua,
    carried: &Carried<L>,
    leaf: &dyn Fn(&L) -> mlua::Result<LuaValue>,
) -> mlua::Result<LuaValue> {
    Ok(match carried {
        Carried::Nil => LuaValue::Nil,
        Carried::Leaf(value) => leaf(value)?,
        Carried::Array(list) => {
            let table = lua.create_table_with_capacity(list.len(), 0)?;
            for (index, value) in list.iter().enumerate() {
                table.raw_set(index + 1, uncarry(lua, value, leaf)?)?;
            }
            LuaValue::Table(table)
        }
        Carried::Map(map) => {
            let table = lua.create_table()?;
            for (key, value) in map {
                table.raw_set(lua.create_string(key)?, uncarry(lua, value, leaf)?)?;
            }
            LuaValue::Table(table)
        }
    })
}

/// Whether the class data has the enum item a value names. The other side's word is
/// not taken for it.
fn is_real(model: &DataModel, value: &Value) -> bool {
    match value {
        Value::Enum(item) => model
            .class_db()
            .enum_item(&item.enum_name, EnumKey::Number(item.value))
            .is_some(),
        _ => true,
    }
}

/// A value from the other side as a script value.
fn arrived(shared: &Shared, lua: &Lua, leaf: &RemoteLeaf) -> mlua::Result<LuaValue> {
    match leaf {
        RemoteLeaf::Buffer(bytes) => lua.create_buffer(bytes).map(LuaValue::Buffer),
        RemoteLeaf::Enum(name) => {
            let known = {
                let model = shared.model.borrow();
                name.as_ref()
                    .is_none_or(|name| model.class_db().enum_info(name).is_some())
            };
            if !known {
                return Ok(LuaValue::Nil);
            }
            lua.create_userdata(EnumRef(name.clone()))
                .map(LuaValue::UserData)
        }
        RemoteLeaf::Value(value) => {
            if !is_real(&shared.model.borrow(), value) {
                return Ok(LuaValue::Nil);
            }
            // What a client made did not cross with its name, and the server asks for
            // none: it takes only what it has, and no object, which is named by a count
            // of its own side.
            if let Value::Content(Some(name)) = value {
                if name.starts_with(made::SCHEME)
                    && super::decides(shared)
                    && (made::is_object(name) || !Made::of(&shared.model.borrow()).has(name))
                {
                    return shared.to_lua(lua, &Value::Content(None));
                }
            }
            shared.to_lua(lua, value)
        }
    }
}
