//! Sensors and the physics controllers that read them: what the simulation and the
//! binding of scripts share of `SensorBase` and `ControllerManager`.
//!
//! What a sensor finds is worked out when it is read, and is this side's alone. It is
//! kept beside the instance and not in the tree, so none of it crosses to another side.

use std::cell::RefCell;

use crate::tree::datamodel::{DataModel, InstanceId};
use crate::value::vector::{direction, dot, scale};
use crate::value::{CFrame, Value};

/// The class every sensor derives from.
pub const CLASS: &str = "SensorBase";

/// The class of what moves an assembly.
pub const MANAGER: &str = "ControllerManager";

/// The signal that tells that what a sensor finds has changed.
pub const CHANGED: &str = "OnSensorOutputChanged";

/// `Enum.Material.Air`.
const AIR: u32 = 1792;

/// `Enum.SensorUpdateType.Manual`.
const MANUAL: u32 = 1;

/// What a sensor finds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sensed {
    /// A `ControllerPartSensor`: a floor or something to climb.
    Part {
        /// The part, or the `Terrain`.
        part: Option<InstanceId>,
        /// Where its surface is.
        frame: CFrame,
        /// The surface's outward direction there.
        normal: [f32; 3],
        /// The number of its `Material`.
        material: u32,
    },
    /// A `BuoyancySensor`.
    Water {
        /// All of the part is in water, with a voxel of it above.
        full: bool,
        /// Any of it is.
        touching: bool,
    },
    /// An `AtmosphereSensor`.
    Air {
        /// How dense the air is there.
        density: f32,
        /// How the air moves, seen from the part.
        wind: [f32; 3],
    },
    /// A `FluidForceSensor`: how the air pushed the part's assembly.
    Fluid(FluidForce),
}

/// The push of the air on an assembly, in the world's axes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FluidForce {
    /// The push.
    pub force: [f32; 3],
    /// How it turns the assembly about its centre of mass.
    pub torque: [f32; 3],
    /// Where the push goes through, from the centre of mass.
    pub center: [f32; 3],
}

impl Sensed {
    /// A `ControllerPartSensor` that finds nothing.
    pub const NOTHING: Sensed = Sensed::Part {
        part: None,
        frame: CFrame::IDENTITY,
        normal: [0.0, 1.0, 0.0],
        material: AIR,
    };

    /// Each of the sensor's properties and its value.
    pub fn values(&self) -> Vec<(&'static str, Value)> {
        match *self {
            Sensed::Part {
                part,
                frame,
                normal,
                material,
            } => vec![
                ("SensedPart", Value::Instance(part)),
                ("HitFrame", Value::CFrame(frame)),
                ("HitNormal", Value::Vector3(normal)),
                ("SensedMaterial", Value::enum_item("Material", material)),
            ],
            Sensed::Water { full, touching } => vec![
                ("FullySubmerged", Value::Bool(full)),
                ("TouchingSurface", Value::Bool(touching)),
            ],
            Sensed::Air { density, wind } => vec![
                ("AirDensity", Value::Number(f64::from(density))),
                ("RelativeWindVelocity", Value::Vector3(wind)),
            ],
            Sensed::Fluid(FluidForce {
                force,
                torque,
                center,
            }) => vec![
                ("Force", Value::Vector3(force)),
                ("Torque", Value::Vector3(torque)),
                ("CenterOfPressure", Value::Vector3(center)),
            ],
        }
    }
}

/// Whether a sensor has a property of that name that says what it finds.
pub fn is_output(property: &str) -> bool {
    matches!(
        property,
        "SensedPart"
            | "HitFrame"
            | "HitNormal"
            | "SensedMaterial"
            | "FullySubmerged"
            | "TouchingSurface"
            | "AirDensity"
            | "RelativeWindVelocity"
            | "Force"
            | "Torque"
            | "CenterOfPressure"
    )
}

/// Whether a sensor finds only what scripts write into it.
pub fn is_manual(model: &DataModel, sensor: InstanceId) -> bool {
    model.read(sensor).item("UpdateType", 0) == MANUAL
}

#[derive(Default)]
struct Last(RefCell<Option<Sensed>>);

/// What the sensor last found, if it has looked.
pub fn last(model: &DataModel, sensor: InstanceId) -> Option<Sensed> {
    *model.attached::<Last>(sensor).ok()?.0.borrow()
}

/// Notes what a sensor finds now, and queues the signal if it is something else than it
/// found last.
pub fn note(model: &mut DataModel, sensor: InstanceId, now: Sensed) {
    let Ok(last) = model.attached::<Last>(sensor) else {
        return;
    };
    let before = last.0.replace(Some(now));
    // A sensor that has never looked says what a new one does.
    let changed = match before {
        Some(before) => before != now,
        None => now != Sensed::NOTHING,
    };
    if changed {
        model.fire_named(sensor, CHANGED, &[]);
    }
}

/// What a sensor that scripts write has in it.
pub fn written(model: &DataModel, sensor: InstanceId) -> Sensed {
    let read = model.read(sensor);
    if read.is("BuoyancySensor") {
        return Sensed::Water {
            full: read.flag("FullySubmerged", false),
            touching: read.flag("TouchingSurface", false),
        };
    }
    let normal = read.finite_vector("HitNormal").and_then(direction);
    Sensed::Part {
        part: read.instance("SensedPart"),
        frame: read.cframe("HitFrame").unwrap_or(CFrame::IDENTITY),
        normal: normal.unwrap_or([0.0, 1.0, 0.0]),
        material: read.item("SensedMaterial", AIR),
    }
}

/// What a value set on a sensor or a `ControllerManager` becomes; `None` for one that
/// stays as it is given.
pub fn constrained(
    model: &DataModel,
    id: InstanceId,
    property: &str,
    value: &Value,
) -> Option<Value> {
    let is = |class: &str| model.is_a(id, class) == Ok(true);
    match (property, value) {
        ("FacingDirection", Value::Vector3(way)) if is(MANAGER) => {
            Some(Value::Vector3(direction(*way).unwrap_or_default()))
        }
        // One that is no direction is ignored.
        ("UpDirection", Value::Vector3(way)) if is(MANAGER) => {
            let up = way.iter().all(|n| n.is_finite()).then(|| direction(*way));
            let up = up.flatten().unwrap_or_else(|| up_of(model, id));
            Some(Value::Vector3(up))
        }
        ("LadderSearchHeight" | "LadderSearchOffset", Value::Number(n))
            if is("ControllerPartSensor") =>
        {
            Some(Value::Number(n.max(0.0)))
        }
        _ => None,
    }
}

/// The way that is up for what a `ControllerManager` moves.
pub fn up_of(model: &DataModel, manager: InstanceId) -> [f32; 3] {
    let up = model.read(manager).finite_vector("UpDirection");
    up.and_then(direction).unwrap_or([0.0, 1.0, 0.0])
}

/// The way a `ControllerManager` is asked to go, no longer than 1.
pub fn way_of(model: &DataModel, manager: InstanceId) -> [f32; 3] {
    let way = model.read(manager).finite_vector("MovingDirection");
    let way = way.unwrap_or_default();
    let long = dot(way, way).sqrt();
    if long > 1.0 {
        scale(way, 1.0 / long)
    } else {
        way
    }
}

/// The `ControllerManager` in `Workspace` whose `RootPart` that is.
pub fn manager_of(model: &DataModel, root: InstanceId) -> Option<InstanceId> {
    let workspace = model.service("Workspace")?;
    model.instances_of(MANAGER).find(|manager| {
        model.read(*manager).instance("RootPart") == Some(root)
            && model.is_descendant_of(*manager, workspace) == Ok(true)
    })
}

/// The fastest any controller of a `ControllerManager` goes, in studs a second.
pub fn top_speed(model: &DataModel, manager: InstanceId) -> f32 {
    let controllers = model.children(manager).unwrap_or_default().into_iter();
    let factor = controllers
        .filter(|id| model.is_a(*id, "ControllerBase") == Ok(true))
        .map(|id| model.read(id).number("MoveSpeedFactor", 1.0))
        .fold(1.0, f32::max);
    model.read(manager).number("BaseMoveSpeed", 16.0).max(0.0) * factor
}
