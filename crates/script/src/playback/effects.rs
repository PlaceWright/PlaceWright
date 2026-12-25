//! Effects as scripts see them: the methods of a `ParticleEmitter`, a `Trail` and a
//! `Beam`, whose particles and pieces only what draws them keeps, and what an
//! `Explosion` does to the parts and characters round it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::effects::EffectCommand;
use placewright_core::value::vector::length;
use placewright_core::{DataModel, InstanceId, Listener, Signal, Value};

use crate::runtime::call::{cannot_cast, guard, number_of, share_method};
use crate::runtime::signal::{fire, flush_if_immediate};
use crate::runtime::task::Task;
use crate::runtime::Shared;

const EMITTER: &str = "ParticleEmitter";
const TRAIL: &str = "Trail";
const BEAM: &str = "Beam";
const EXPLOSION: &str = "Explosion";

pub(crate) const METHODS: [(&str, &str); 4] = [
    ("Emit", EMITTER),
    ("Clear", EMITTER),
    ("Clear", TRAIL),
    ("SetTextureOffset", BEAM),
];

/// Those of the emitter and the trail fire for nothing on Roblox either.
pub(crate) const SIGNALS: [(&str, &[&str]); 3] = [
    (EXPLOSION, &["Hit"]),
    (EMITTER, &["OnEmitRequested", "OnClearRequested"]),
    (TRAIL, &["OnClearRequested"]),
];

/// How many particles `Emit` gives off unless told.
const EMITS: f64 = 16.0;
/// The widest an explosion reaches, in studs.
const MOST_RADIUS: f64 = 100.0;
/// `Enum.ExplosionType.NoCraters`. Any other digs.
const NO_CRATERS: u32 = 0;
/// How long an explosion stays in the tree once it has gone off, in seconds.
const LASTS: f64 = 3.0;
/// How long its pressure pushes, in seconds: a part gains the speed that pressure on
/// its area for this long gives its mass.
const PUSHES: f32 = 6.0e-4;
/// The fastest it throws a part, in studs a second.
const FASTEST: f32 = 300.0;
/// What a cubic stud of a part weighs, for how far it is thrown.
const DENSITY: f32 = 0.7;

/// What was asked of effects, and the explosions that have not gone off.
#[derive(Default)]
pub(crate) struct EffectState {
    asked: RefCell<Vec<EffectCommand>>,
    /// Whether the host shows effects. Until it says so nothing asked is kept.
    shown: Cell<bool>,
    fresh: RefCell<Vec<InstanceId>>,
}

/// What was asked of effects since the last time. From the first time on it is kept.
pub(crate) fn take(shared: &Shared) -> Vec<EffectCommand> {
    shared.effects.shown.set(true);
    std::mem::take(&mut *shared.effects.asked.borrow_mut())
}

/// Something was asked of an effect, by a script here or on the server.
pub(crate) fn ask(shared: &Shared, command: EffectCommand) {
    if shared.effects.shown.get() {
        shared.effects.asked.borrow_mut().push(command);
    }
}

/// Starts listening for each `Explosion` that enters `Workspace`, and takes those in it.
pub(crate) fn watch(shared: &Rc<Shared>) {
    let mut model = shared.model.borrow_mut();
    let Some(workspace) = model.service("Workspace") else {
        return;
    };
    for id in model.descendants(workspace).unwrap_or_default() {
        if model.is_a(id, EXPLOSION) == Ok(true) {
            shared.effects.fresh.borrow_mut().push(id);
        }
    }
    let weak = Rc::downgrade(shared);
    let arrived: Listener = Rc::new(move |args: &[Value]| {
        let (Some(shared), Some(Value::Instance(Some(id)))) = (weak.upgrade(), args.first()) else {
            return;
        };
        if shared.model.borrow().is_a(*id, EXPLOSION) == Ok(true) {
            shared.effects.fresh.borrow_mut().push(*id);
        }
    });
    let _ = model.connect(workspace, Signal::DescendantAdded, arrived);
}

/// Sets off each explosion that has entered `Workspace` and is this side's own to set
/// off, as `own` says.
pub(crate) fn explode(shared: &Rc<Shared>, own: &dyn Fn(InstanceId) -> bool) {
    let fresh = std::mem::take(&mut *shared.effects.fresh.borrow_mut());
    for id in fresh.into_iter().filter(|id| own(*id)) {
        set_off(shared, id);
    }
}

/// How far a point is from the nearest place of a part's box, and from its middle.
fn away(model: &DataModel, part: InstanceId, point: [f32; 3]) -> Option<(f32, f32)> {
    let place = model.read(part).cframe("CFrame")?;
    let size = model.read(part).vector("Size").unwrap_or_default();
    let to = [0, 1, 2].map(|i| point[i] - place.position[i]);
    // Along the part's own axes, past its faces.
    let past = [0, 1, 2].map(|axis| {
        let along: f32 = (0..3).map(|row| to[row] * place.rotation[row][axis]).sum();
        (along.abs() - size[axis] / 2.0).max(0.0)
    });
    Some((length(past), length(to)))
}

/// The nearest model above an instance that holds a `Humanoid`, and that.
fn character(model: &DataModel, part: InstanceId) -> Option<(InstanceId, InstanceId)> {
    let mut at = model.parent(part).ok()??;
    loop {
        if let Ok(Some(humanoid)) = model.find_first_child_of_class(at, "Humanoid") {
            return Some((at, humanoid));
        }
        at = model.parent(at).ok()??;
    }
}

/// What one explosion does: it tells of each part it reaches, throws those that are
/// free, breaks the joints near its middle and so kills whoever they held together,
/// digs a crater as wide as it reaches, and leaves the tree a little later.
fn set_off(shared: &Rc<Shared>, id: InstanceId) {
    let mut hits = Vec::new();
    let mut time_scale = 1.0;
    let mut crater = None;
    {
        let mut model = shared.model.borrow_mut();
        let Some(workspace) = model.service("Workspace") else {
            return;
        };
        if model.is_descendant_of(id, workspace) != Ok(true) {
            return;
        }
        let read = model.read(id);
        let middle = read.vector("Position").unwrap_or_default();
        let radius = read.wide_number("BlastRadius", 4.0).clamp(0.0, MOST_RADIUS) as f32;
        let pressure = read.wide_number("BlastPressure", 500_000.0).max(0.0) as f32;
        let breaks = read
            .wide_number("DestroyJointRadiusPercent", 1.0)
            .clamp(0.0, 1.0) as f32;
        let craters = !matches!(model.get(id, "ExplosionType"), Ok(Value::Enum(kind)) if kind.value == NO_CRATERS);
        time_scale = read.wide_number("TimeScale", time_scale);
        let mut broken = Vec::new();
        let mut joints = Vec::new();
        for part in model.descendants(workspace).unwrap_or_default() {
            let is = |class: &str| model.is_a(part, class) == Ok(true);
            if is("JointInstance") || is("WeldConstraint") {
                joints.push(part);
                continue;
            }
            if !is("BasePart") || is("Terrain") {
                continue;
            }
            let Some((near, far)) = away(&model, part, middle) else {
                continue;
            };
            if near > radius {
                continue;
            }
            hits.push((part, far));
            if pressure > 0.0 && breaks > 0.0 && near <= radius * breaks {
                broken.push(part);
            }
        }
        if pressure > 0.0 {
            let terrain = model.find_first_child_of_class(workspace, "Terrain");
            crater = terrain
                .ok()
                .flatten()
                .filter(|_| craters)
                .map(|terrain| (terrain, middle, radius));
            for (part, _) in &hits {
                throw(&mut model, *part, middle, pressure);
            }
        }
        if !broken.is_empty() {
            break_joints(&mut model, &broken, &joints);
        }
    }
    if let Some((terrain, middle, radius)) = crater {
        // Fails only for a terrain already gone, which needs nothing more.
        let _ = crate::world::terrain::crater(shared, terrain, middle, radius);
    }
    for (part, far) in hits {
        let args = [Value::Instance(Some(part)), Value::Number(f64::from(far))];
        fire(shared, id, "Hit", &args);
    }
    let leaves = Task::Host(Box::new(move |shared: &Rc<Shared>| {
        let _ = shared.model.borrow_mut().set_parent(id, None);
        flush_if_immediate(shared);
    }));
    let lasts = LASTS / time_scale.clamp(0.1, 1.0);
    shared.schedule(leaves, |scheduler, task| scheduler.delay(lasts, task));
}

/// Gives a free part the speed the blast throws it at, straight away from its middle.
fn throw(model: &mut DataModel, part: InstanceId, middle: [f32; 3], pressure: f32) {
    if model.read(part).flag("Anchored", true) {
        return;
    }
    let Some(place) = model.read(part).cframe("CFrame") else {
        return;
    };
    let size = model
        .read(part)
        .vector("Size")
        .unwrap_or_default()
        .map(|n| n.abs().max(0.05));
    let to = [0, 1, 2].map(|i| place.position[i] - middle[i]);
    let far = length(to);
    let way = if far > 0.01 {
        to.map(|n| n / far)
    } else {
        [0.0, 1.0, 0.0]
    };
    let volume = size[0] * size[1] * size[2];
    let area = volume.powf(2.0 / 3.0);
    let speed = (pressure * area * PUSHES / (volume * DENSITY)).min(FASTEST);
    let was = model
        .read(part)
        .vector("AssemblyLinearVelocity")
        .unwrap_or_default();
    let now = [0, 1, 2].map(|i| was[i] + way[i] * speed);
    let _ = model.set(part, "AssemblyLinearVelocity", Value::Vector3(now));
}

/// Breaks the joints of the parts near a blast. A character it would take apart dies,
/// unless a `ForceField` keeps it whole.
fn break_joints(model: &mut DataModel, broken: &[InstanceId], joints: &[InstanceId]) {
    let kept = |model: &DataModel, part: InstanceId| {
        character(model, part).is_some_and(|(whole, _)| {
            matches!(
                model.find_first_child_of_class(whole, "ForceField"),
                Ok(Some(_))
            )
        })
    };
    let mut dead = Vec::new();
    for part in broken {
        if let Some((_, humanoid)) = character(model, *part) {
            if !kept(model, *part) && !dead.contains(&humanoid) {
                dead.push(humanoid);
            }
        }
    }
    for humanoid in dead {
        let _ = model.set(humanoid, "Health", Value::Number(0.0));
    }
    for joint in joints {
        let ends = ["Part0", "Part1"].map(|name| model.read(*joint).instance(name));
        let near = ends.iter().flatten().any(|part| broken.contains(part));
        // A character's own joints are its death's to break.
        let spared = ends
            .iter()
            .flatten()
            .any(|part| character(model, *part).is_some());
        if near && !spared {
            let _ = model.destroy(*joint);
        }
    }
}

/// Adds the methods to the method table the glue wraps. It comes after the terrain's,
/// whose `Clear` it shares.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;
    let s = shared.clone();
    let emit = guard(lua, "Emit", move |_, args| {
        let emitter = args.this()?;
        let count = match args.get(1) {
            LuaValue::Nil => EMITS,
            given => match number_of(given) {
                Some(count) => count,
                None => return cannot_cast(given, "int"),
            },
        };
        if count >= 1.0 {
            ask(
                &s,
                EffectCommand::Emit {
                    emitter,
                    count: count as u32,
                },
            );
        }
        Ok(LuaValue::Nil)
    })?;
    methods.raw_set("Emit", emit)?;
    let s = shared.clone();
    let offset = guard(lua, "SetTextureOffset", move |_, args| {
        let beam = args.this()?;
        let offset = match args.get(1) {
            LuaValue::Nil => 0.0,
            given => match number_of(given) {
                Some(offset) => offset as f32,
                None => return cannot_cast(given, "float"),
            },
        };
        ask(&s, EffectCommand::TextureOffset { beam, offset });
        Ok(LuaValue::Nil)
    })?;
    methods.raw_set("SetTextureOffset", offset)?;
    let s = shared.clone();
    let mine = guard(lua, "Clear", move |_, args| {
        let effect = args.this_of_any(&s, &[EMITTER, TRAIL])?;
        ask(&s, EffectCommand::Clear { effect });
        Ok(LuaValue::Nil)
    })?;
    share_method(lua, shared, &methods, "Clear", vec![EMITTER, TRAIL], mine)
}
