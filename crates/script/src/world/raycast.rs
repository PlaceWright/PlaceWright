//! `Workspace:Raycast` and `RaycastParams`, over a ray cast the host supplies.
//!
//! This crate knows no physics. The host hands the runtime a function that casts a
//! ray through whatever it simulates; without one a ray hits nothing.

use std::cell::RefCell;
use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::{DataModel, InstanceId, Value};

use crate::runtime::call::{fail, guard, instance_of};
use crate::runtime::Shared;
use crate::values::{from_lua, script_type_name};

const CLASS: &str = "Workspace";
const FILTER_ENUM: &str = "RaycastFilterType";
/// The number of `RaycastFilterType.Include`.
const INCLUDE: u32 = 1;

/// The methods this module adds, and the class each belongs to.
pub(crate) const METHODS: [(&str, &str); 1] = [("Raycast", CLASS)];

/// What a ray hit, as the host reports it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RaycastHit {
    /// The part hit.
    pub instance: InstanceId,
    /// Where, in studs.
    pub position: [f32; 3],
    /// The surface's outward direction there, of length 1.
    pub normal: [f32; 3],
    /// How far from the ray's origin, in studs.
    pub distance: f32,
    /// The number of the `Enum.Material` item where it hit, for an instance whose
    /// material differs from place to place, such as the terrain. Nothing for a part:
    /// its own `Material` tells.
    pub material: Option<u32>,
}

/// One ray for the host to cast.
pub struct RaycastQuery<'a> {
    /// Where the ray starts, in studs.
    pub origin: [f32; 3],
    /// The way it goes. Its length is how far it reaches.
    pub direction: [f32; 3],
    /// Says yes for a part the ray must pass through.
    pub skip: &'a dyn Fn(InstanceId) -> bool,
    /// Whether the ray passes through terrain water: `RaycastParams.IgnoreWater`.
    pub ignore_water: bool,
}

type Caster = Box<dyn Fn(&RaycastQuery) -> Option<RaycastHit>>;

/// The host's ray cast, if it gave one.
#[derive(Default)]
pub(crate) struct RaycastState {
    caster: RefCell<Option<Caster>>,
}

impl RaycastState {
    pub(crate) fn set(&self, caster: Caster) {
        *self.caster.borrow_mut() = Some(caster);
    }

    /// Casts a ray, if the host gave a way to.
    pub(crate) fn cast(&self, query: &RaycastQuery) -> Option<RaycastHit> {
        let caster = self.caster.borrow();
        caster.as_ref().and_then(|cast| cast(query))
    }
}

/// The instances a `RaycastParams` lists and whether they are the only ones to hit.
fn filter_of(params: &LuaValue) -> mlua::Result<(Vec<InstanceId>, bool)> {
    let table = match params {
        LuaValue::Nil => return Ok((Vec::new(), false)),
        LuaValue::Table(table) => table,
        other => {
            return fail(format!(
                "Unable to cast {} to RaycastParams",
                script_type_name(other)
            ))
        }
    };
    let mut listed = Vec::new();
    if let LuaValue::Table(instances) = table.raw_get::<LuaValue>("FilterDescendantsInstances")? {
        for value in instances.sequence_values::<LuaValue>() {
            if let Some(id) = instance_of(&value?) {
                listed.push(id);
            }
        }
    }
    let include = match from_lua(&table.raw_get::<LuaValue>("FilterType")?) {
        Ok(Value::Enum(item)) => &*item.enum_name == FILTER_ENUM && item.value == INCLUDE,
        _ => false,
    };
    Ok((listed, include))
}

fn is_listed(model: &DataModel, listed: &[InstanceId], id: InstanceId) -> bool {
    listed
        .iter()
        .any(|&entry| entry == id || model.is_descendant_of(id, entry).unwrap_or(false))
}

fn vector(lua: &Lua, shared: &Shared, v: [f32; 3]) -> mlua::Result<LuaValue> {
    shared.to_lua(lua, &Value::Vector3(v))
}

/// Adds `Workspace:Raycast` to the method table and `RaycastParams` to the libraries.
pub(crate) fn register(
    lua: &Lua,
    shared: &Rc<Shared>,
    raw: &Table,
    libraries: &Table,
) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;

    let s = shared.clone();
    methods.raw_set(
        "Raycast",
        guard(lua, "Raycast", move |lua, args| {
            let id = args.this()?;
            if !s.model.borrow().is_a(id, CLASS).unwrap_or(false) {
                return fail("Expected ':' not '.' calling member function Raycast");
            }
            let mut rays = [[0.0; 3]; 2];
            for (index, ray) in rays.iter_mut().enumerate() {
                let given = args.get(index + 1);
                if given.is_nil() {
                    return fail(format!("Argument {} missing or nil", index + 1));
                }
                let Ok(Value::Vector3(v)) = from_lua(given) else {
                    return fail(format!(
                        "Unable to cast {} to Vector3",
                        script_type_name(given)
                    ));
                };
                *ray = v;
            }
            let (listed, include) = filter_of(args.get(3))?;
            let ignore_water = match args.get(3) {
                LuaValue::Table(params) => {
                    matches!(params.raw_get("IgnoreWater")?, LuaValue::Boolean(true))
                }
                _ => false,
            };
            let hit = {
                let caster = s.raycast.caster.borrow();
                let Some(caster) = caster.as_ref() else {
                    return Ok(LuaValue::Nil);
                };
                let model = s.model.borrow();
                let skip = |part: InstanceId| is_listed(&model, &listed, part) != include;
                caster(&RaycastQuery {
                    origin: rays[0],
                    direction: rays[1],
                    skip: &skip,
                    ignore_water,
                })
            };
            let Some(hit) = hit else {
                return Ok(LuaValue::Nil);
            };
            let material = match hit.material {
                Some(item) => Some(Value::enum_item("Material", item)),
                None => s.model.borrow().get(hit.instance, "Material").ok(),
            };
            let result = lua.create_table()?;
            result.raw_set("Instance", s.instance(lua, hit.instance)?)?;
            result.raw_set("Position", vector(lua, &s, hit.position)?)?;
            result.raw_set("Normal", vector(lua, &s, hit.normal)?)?;
            result.raw_set("Distance", f64::from(hit.distance))?;
            if let Some(material) = material {
                result.raw_set("Material", s.to_lua(lua, &material)?)?;
            }
            result.set_readonly(true);
            Ok(LuaValue::Table(result))
        })?,
    )?;

    let s = shared.clone();
    let new = guard(lua, "new", move |lua, _| {
        let params = lua.create_table()?;
        params.raw_set("FilterDescendantsInstances", lua.create_table()?)?;
        params.raw_set("IgnoreWater", false)?;
        params.raw_set(
            "FilterType",
            s.to_lua(lua, &Value::enum_item(FILTER_ENUM, 0))?,
        )?;
        Ok(params)
    })?;
    let library = lua.create_table()?;
    library.raw_set("new", new)?;
    libraries.raw_set("RaycastParams", library)
}
