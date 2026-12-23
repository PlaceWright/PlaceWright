//! `Workspace:Raycast`, over a ray cast the host supplies.
//!
//! This crate knows no physics. The host hands the runtime a function that casts a
//! ray through whatever it simulates; without one a ray hits nothing.

use std::cell::RefCell;
use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::{InstanceId, Value};

use crate::runtime::call::guard;
use crate::runtime::Shared;
use crate::values::query_params::{Kind, QueryParams};

const CLASS: &str = "Workspace";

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

fn vector(lua: &Lua, shared: &Shared, v: [f32; 3]) -> mlua::Result<LuaValue> {
    shared.to_lua(lua, &Value::Vector3(v))
}

/// Adds `Workspace:Raycast` to the method table.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;

    let s = shared.clone();
    methods.raw_set(
        "Raycast",
        guard(lua, "Raycast", move |lua, args| {
            args.this_of(&s, CLASS)?;
            let (origin, direction) = (args.cast_vector3(1)?, args.cast_vector3(2)?);
            let params = QueryParams::of(args.get(3), Kind::Raycast)?;
            let hit = {
                let caster = s.raycast.caster.borrow();
                let Some(caster) = caster.as_ref() else {
                    return Ok(LuaValue::Nil);
                };
                let model = s.model.borrow();
                let skip = |part: InstanceId| params.skips(&model, part);
                caster(&RaycastQuery {
                    origin,
                    direction,
                    skip: &skip,
                    ignore_water: params.ignore_water,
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
    )
}
