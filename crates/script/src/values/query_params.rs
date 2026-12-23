//! `RaycastParams` and `OverlapParams`: what a spatial query looks at and what it
//! passes by. A query takes a copy of what the parameters say when it is asked, with
//! [`QueryParams::of`].

use std::cell::RefCell;
use std::rc::Rc;

use mlua::Value as LuaValue;
use mlua::{AnyUserData, Lua, Table, UserData, UserDataFields, UserDataMethods};
use placewright_core::{DataModel, InstanceId, Value};

use crate::runtime::call::{cannot_cast, fail, guard, instance_of, key_text};
use crate::runtime::Shared;
use crate::values::value_types::enum_number;
use crate::values::{glue_meta, library, script_type_name};

const FILTER_ENUM: &str = "RaycastFilterType";
/// The number of `RaycastFilterType.Include`.
const INCLUDE: u32 = 1;

/// Which of the two types it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Raycast,
    Overlap,
}

impl Kind {
    fn type_name(self) -> &'static str {
        match self {
            Kind::Raycast => "RaycastParams",
            Kind::Overlap => "OverlapParams",
        }
    }
}

/// What a query is asked to keep to.
#[derive(Clone, Debug)]
pub(crate) struct QueryParams {
    kind: Kind,
    /// Instances passed by, with all below them.
    exclude: Option<Vec<InstanceId>>,
    /// The only instances looked at, with all below them.
    include: Option<Vec<InstanceId>>,
    /// The older list, and whether it is of what to look at.
    listed: Vec<InstanceId>,
    listed_is_include: bool,
    /// Whether a ray passes through terrain water.
    pub(crate) ignore_water: bool,
    /// The collision group the query is of.
    pub(crate) collision_group: String,
    /// Whether `CanCollide` decides in place of `CanQuery`.
    pub(crate) respect_can_collide: bool,
    /// Whether every part counts, whatever its collision properties say.
    pub(crate) brute_force: bool,
    /// How much a cast shape is grown, in studs.
    pub(crate) margin: f64,
    /// How much a cast shape has grown by the end of the cast, as a share of its size.
    pub(crate) size_gradient: f64,
    /// The most parts an overlap query gives; 0 for no limit.
    pub(crate) max_parts: usize,
    /// How far apart still counts as touching, in studs.
    pub(crate) tolerance: f64,
}

impl QueryParams {
    pub(crate) fn new(kind: Kind) -> Self {
        QueryParams {
            kind,
            exclude: None,
            include: None,
            listed: Vec::new(),
            listed_is_include: false,
            ignore_water: false,
            collision_group: "Default".to_owned(),
            respect_can_collide: false,
            brute_force: false,
            margin: 0.0,
            size_gradient: 0.0,
            max_parts: 0,
            tolerance: 0.0,
        }
    }

    /// The parameters a script gave a query: the defaults for nil.
    pub(crate) fn of(value: &LuaValue, kind: Kind) -> mlua::Result<QueryParams> {
        match value {
            LuaValue::Nil => return Ok(QueryParams::new(kind)),
            LuaValue::UserData(data) => {
                if let Ok(params) = data.borrow::<ParamsRef>() {
                    let params = params.0.borrow();
                    if params.kind == kind {
                        return Ok(params.clone());
                    }
                }
            }
            _ => {}
        }
        cannot_cast(value, kind.type_name())
    }

    /// Whether the query passes an instance by. What is left out wins over what is let
    /// in.
    pub(crate) fn skips(&self, model: &DataModel, id: InstanceId) -> bool {
        let among = |list: &[InstanceId]| {
            list.iter()
                .any(|&entry| entry == id || model.is_descendant_of(id, entry).unwrap_or(false))
        };
        self.exclude.as_deref().is_some_and(among)
            || self.include.as_deref().is_some_and(|list| !among(list))
            || among(&self.listed) != self.listed_is_include
    }
}

/// One `RaycastParams` or `OverlapParams` a script holds.
pub(crate) struct ParamsRef(RefCell<QueryParams>);

impl UserData for ParamsRef {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        glue_meta(fields, "params", "QueryParams", &["__index", "__newindex"]);
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method("__tostring", |_, this, ()| {
            let params = this.0.borrow();
            Ok(format!(
                "{}{{IgnoreWater={}, CollisionGroup={}}}",
                params.kind.type_name(),
                params.ignore_water,
                params.collision_group
            ))
        });
    }
}

/// The type name of a script value that is one of these.
pub(crate) fn type_name(data: &AnyUserData) -> Option<&'static str> {
    let params = data.borrow::<ParamsRef>().ok()?;
    let kind = params.0.borrow().kind;
    Some(kind.type_name())
}

fn params_of(value: &LuaValue) -> mlua::Result<mlua::UserDataRef<ParamsRef>> {
    if let LuaValue::UserData(data) = value {
        if let Ok(params) = data.borrow::<ParamsRef>() {
            return Ok(params);
        }
    }
    fail("Expected ':' not '.' calling member function of query parameters")
}

/// The instances of an array.
fn list(value: &LuaValue, key: &str) -> mlua::Result<Vec<InstanceId>> {
    let LuaValue::Table(table) = value else {
        return fail(format!(
            "Unable to assign property {key}. Array expected, got {}",
            script_type_name(value)
        ));
    };
    let mut out = Vec::new();
    for value in table.sequence_values::<LuaValue>() {
        let value = value?;
        match instance_of(&value) {
            Some(id) => out.push(id),
            None => return cannot_cast(&value, "Instance"),
        }
    }
    Ok(out)
}

/// Whether both types have the property, or the one that has it.
fn owner(key: &str) -> Option<Option<Kind>> {
    Some(match key {
        "ExcludeInstances"
        | "IncludeInstances"
        | "FilterDescendantsInstances"
        | "FilterType"
        | "CollisionGroup"
        | "RespectCanCollide"
        | "BruteForceAllSlow" => None,
        "IgnoreWater" | "Margin" | "SizeGradient" => Some(Kind::Raycast),
        "MaxParts" | "Tolerance" => Some(Kind::Overlap),
        _ => return None,
    })
}

fn check_member(params: &QueryParams, key: &str) -> mlua::Result<()> {
    match owner(key) {
        Some(kind) if kind.is_none_or(|kind| kind == params.kind) => Ok(()),
        _ => fail(format!(
            "{key} is not a valid member of {}",
            params.kind.type_name()
        )),
    }
}

fn get(lua: &Lua, shared: &Shared, params: &QueryParams, key: &str) -> mlua::Result<LuaValue> {
    let instances = |ids: &[InstanceId]| {
        let table = lua.create_table_with_capacity(ids.len(), 0)?;
        for &id in ids {
            table.raw_push(shared.instance(lua, id)?)?;
        }
        Ok(LuaValue::Table(table))
    };
    let optional = |ids: &Option<Vec<InstanceId>>| match ids {
        Some(ids) => instances(ids),
        None => Ok(LuaValue::Nil),
    };
    match key {
        "ExcludeInstances" => optional(&params.exclude),
        "IncludeInstances" => optional(&params.include),
        "FilterDescendantsInstances" => instances(&params.listed),
        "FilterType" => {
            let item = Value::enum_item(FILTER_ENUM, u32::from(params.listed_is_include));
            shared.to_lua(lua, &item)
        }
        "IgnoreWater" => Ok(LuaValue::Boolean(params.ignore_water)),
        "RespectCanCollide" => Ok(LuaValue::Boolean(params.respect_can_collide)),
        "BruteForceAllSlow" => Ok(LuaValue::Boolean(params.brute_force)),
        "CollisionGroup" => Ok(LuaValue::String(
            lua.create_string(&params.collision_group)?,
        )),
        "Margin" => Ok(LuaValue::Number(params.margin)),
        "SizeGradient" => Ok(LuaValue::Number(params.size_gradient)),
        "MaxParts" => Ok(LuaValue::Number(params.max_parts as f64)),
        _ => Ok(LuaValue::Number(params.tolerance)),
    }
}

fn set(shared: &Shared, params: &mut QueryParams, key: &str, given: &LuaValue) -> mlua::Result<()> {
    let wrong = |expected: &str| {
        let got = script_type_name(given);
        mlua::Error::RuntimeError(format!(
            "Unable to assign property {key}. {expected} expected, got {got}"
        ))
    };
    let truth = !matches!(given, LuaValue::Nil | LuaValue::Boolean(false));
    let number = |least: f64| {
        let number = match given {
            LuaValue::Number(n) => *n,
            LuaValue::Integer(n) => *n as f64,
            _ => return Err(wrong("number")),
        };
        if number.is_finite() && number >= least {
            Ok(number)
        } else {
            fail(format!("{key} must be finite and at least {least}"))
        }
    };
    let optional = || {
        Ok::<_, mlua::Error>(match given {
            LuaValue::Nil => None,
            given => Some(list(given, key)?),
        })
    };
    match key {
        "ExcludeInstances" => params.exclude = optional()?,
        "IncludeInstances" => params.include = optional()?,
        "FilterDescendantsInstances" => params.listed = list(given, key)?,
        "FilterType" => match enum_number(shared, given, FILTER_ENUM) {
            Some(number) => params.listed_is_include = number == INCLUDE,
            None => return Err(wrong("EnumItem")),
        },
        "IgnoreWater" => params.ignore_water = truth,
        "RespectCanCollide" => params.respect_can_collide = truth,
        "BruteForceAllSlow" => params.brute_force = truth,
        "CollisionGroup" => match given {
            LuaValue::String(name) => params.collision_group = name.to_string_lossy(),
            _ => return Err(wrong("string")),
        },
        "Margin" => params.margin = number(0.0)?,
        "SizeGradient" => params.size_gradient = number(-1.0)?,
        "MaxParts" => params.max_parts = number(0.0)? as usize,
        _ => params.tolerance = number(0.0)?,
    }
    Ok(())
}

/// Adds the constructors to the libraries and the members to the table the glue wraps.
pub(crate) fn register(
    lua: &Lua,
    shared: &Rc<Shared>,
    raw: &Table,
    libraries: &Table,
) -> mlua::Result<()> {
    for kind in [Kind::Raycast, Kind::Overlap] {
        let new = guard(lua, "new", move |lua, _| {
            lua.create_userdata(ParamsRef(RefCell::new(QueryParams::new(kind))))
        })?;
        libraries.raw_set(kind.type_name(), library(lua, vec![("new", new)])?)?;
    }
    let s = shared.clone();
    raw.raw_set(
        "params_index",
        guard(lua, "index", move |lua, args| {
            let (params, key) = (params_of(args.get(0))?, key_text(args.get(1)));
            let params = params.0.borrow();
            check_member(&params, &key)?;
            get(lua, &s, &params, &key)
        })?,
    )?;
    let s = shared.clone();
    raw.raw_set(
        "params_newindex",
        guard(lua, "newindex", move |_, args| {
            let (params, key) = (params_of(args.get(0))?, key_text(args.get(1)));
            check_member(&params.0.borrow(), &key)?;
            let mut changed = params.0.borrow().clone();
            set(&s, &mut changed, &key, args.get(2))?;
            *params.0.borrow_mut() = changed;
            Ok(())
        })?,
    )?;
    raw.raw_set(
        "params_add",
        guard(lua, "AddToFilter", |_, args| {
            let params = params_of(args.get(0))?;
            let more = match instance_of(args.get(1)) {
                Some(id) => vec![id],
                None => list(args.get(1), "FilterDescendantsInstances")?,
            };
            params.0.borrow_mut().listed.extend(more);
            Ok(())
        })?,
    )
}
