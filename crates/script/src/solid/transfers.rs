//! Images between a mesh and the cage round it: `WrapTarget`'s two methods, and what a
//! `WrapTextureTransfer` prepares for the brushes of an `EditableImage`. What draws the
//! image of a `Decal` with one is `placewright-scene`'s.

use std::cell::RefCell;
use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId};
use placewright_mesh::{Mesh, Transfer};

use super::{add_waiting, editable, image, single, table, Try};
use crate::characters::wraps::{cage, mesh, stretched, CAGE, ORIGIN};
use crate::runtime::call::{cannot_cast, fail, instance_of, missing, or_fail, Args};
use crate::runtime::Shared;

pub(super) const CLASS: &str = "WrapTextureTransfer";
const TARGET: &str = "WrapTarget";

pub(super) const METHODS: [(&str, &str); 3] = [
    ("CreateTextureInCageSpaceAsync", TARGET),
    ("CreateTextureInTargetSpaceAsync", TARGET),
    ("PrepareProjectionMeshDataAsync", CLASS),
];

/// The bounds that stand for those of the cage.
const WHOLE: [[f32; 2]; 2] = [[f32::INFINITY; 2], [f32::NEG_INFINITY; 2]];

const NO_CAGE: &str = "a WrapTarget has to have a cage and be in a MeshPart that has a mesh";

pub(super) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let [(to_cage, _), (to_target, _), (prepare, _)] = METHODS;
    add_waiting(lua, shared, raw, to_cage, &[TARGET], in_cage_space)?;
    add_waiting(lua, shared, raw, to_target, &[TARGET], in_target_space)?;
    add_waiting(lua, shared, raw, prepare, &[CLASS], |_, id, _| {
        Ok(preparing(id))
    })
}

/// What a mesh is laid out from.
#[derive(Clone, Debug, PartialEq)]
struct Inputs {
    mesh: Rc<str>,
    size: [f32; 3],
    cage: (Rc<str>, CFrame),
    reference: Option<Rc<str>>,
    bounds: [[f32; 2]; 2],
    /// How often each mesh that a script edits had been changed.
    edits: [Option<u64>; 3],
}

/// The part a transfer lays an image on: that of the `Decal` it is in.
fn part_under(model: &DataModel, transfer: InstanceId) -> Option<InstanceId> {
    let of = |id: InstanceId, class: &str| {
        let parent = model.parent(id).ok().flatten()?;
        (model.is_a(parent, class) == Ok(true)).then_some(parent)
    };
    of(of(transfer, "Decal")?, "MeshPart")
}

impl Inputs {
    /// What is round the mesh of a part, for the bounds and the cage of a transfer if one
    /// is given.
    fn of(s: &Shared, part: InstanceId, transfer: Option<InstanceId>) -> mlua::Result<Inputs> {
        let found = {
            let model = s.model.borrow();
            let read = model.read(part);
            let named = |id: InstanceId, property: &str| {
                let content = model.read(id).content(property);
                content.filter(|name| !name.is_empty())
            };
            let target = model.find_first_child_of_class(part, TARGET).ok().flatten();
            let round = target.and_then(|target| {
                let origin = model.read(target).cframe(ORIGIN);
                Some((named(target, CAGE)?, origin.unwrap_or(CFrame::IDENTITY)))
            });
            named(part, "MeshContent")
                .zip(round)
                .map(|(mesh, cage)| Inputs {
                    mesh,
                    size: read.finite_vector("Size").unwrap_or([1.0; 3]),
                    cage,
                    reference: transfer.and_then(|id| named(id, "ReferenceCageMeshContent")),
                    bounds: transfer.map_or(WHOLE, |id| {
                        let read = model.read(id);
                        let [low, high] = WHOLE;
                        [
                            read.pair("UVMinBound").unwrap_or(low),
                            read.pair("UVMaxBound").unwrap_or(high),
                        ]
                    }),
                    edits: [None; 3],
                })
        };
        let Some(mut inputs) = found else {
            return fail(NO_CAGE);
        };
        let edits = |name: &str| editable::edits_of(s, name);
        inputs.edits = [
            edits(&inputs.mesh),
            edits(&inputs.cage.0),
            inputs.reference.as_deref().and_then(edits),
        ];
        Ok(inputs)
    }

    /// The mesh laid out as the cage is. `None` while a mesh has still to come.
    fn transfer(&self, s: &Shared) -> mlua::Result<Option<Transfer>> {
        let own = mesh(s, &self.mesh)?;
        let round = mesh(s, &self.cage.0)?;
        let reference = match &self.reference {
            Some(name) => Some(mesh(s, name)?),
            None => None,
        };
        let (Some(own), Some(_), None | Some(Some(_))) = (own, round, &reference) else {
            return Ok(None);
        };
        let stretch = stretched(&self.mesh, &own, self.size);
        let Some(round) = cage(s, self.cage.clone(), stretch)? else {
            return Ok(None);
        };
        let reference = reference.flatten();
        let made = Transfer::new(&own, stretch, &round, reference.as_ref(), self.bounds);
        or_fail(made).map(Some)
    }
}

/// The part a `WrapTarget` is of.
fn part_of(s: &Shared, target: InstanceId) -> mlua::Result<InstanceId> {
    let model = s.model.borrow();
    let part = model.parent(target).ok().flatten();
    match part.filter(|part| model.is_a(*part, "MeshPart") == Ok(true)) {
        Some(part) => Ok(part),
        None => fail(NO_CAGE),
    }
}

/// `WrapTarget:CreateTextureInCageSpaceAsync(texture, options?)`.
fn in_cage_space(s: &Shared, target: InstanceId, args: &Args) -> mlua::Result<Try> {
    let texture = image::given(s, args.get(1), 1)?;
    let mut bounds = WHOLE;
    if let Some(options) = table(args.get(2))? {
        for pair in options.pairs::<LuaValue, LuaValue>() {
            let (key, value) = pair?;
            let name = key.to_string()?;
            let place = match &*name {
                "MinUVBounds" => 0,
                "MaxUVBounds" => 1,
                _ => return fail(format!("{name} is not an option of this method")),
            };
            bounds[place] = image::pair_of(&value)?;
            if !bounds[place].iter().all(|n| n.is_finite()) {
                return fail("the bounds have to be finite");
            }
        }
        let [low, high] = bounds;
        let are_given = low[0].is_finite() && high[0].is_finite();
        if are_given && (0..2).any(|axis| high[axis] <= low[axis]) {
            return fail("MaxUVBounds has to be greater than MinUVBounds on both axes");
        }
    }
    Ok(single(move |lua, s| {
        let mut inputs = Inputs::of(s, part_of(s, target)?, None)?;
        inputs.bounds = bounds;
        let Some(made) = inputs.transfer(s)? else {
            return Ok(None);
        };
        let of_cage: Vec<_> = made.mesh.vertices.iter().map(|vertex| vertex.uv).collect();
        let to = image::carry(s, texture, &made, &made.own, &of_cage)?;
        s.instance(lua, to).map(Some)
    }))
}

/// `WrapTarget:CreateTextureInTargetSpaceAsync(texture, wrapTextureTransfer)`.
fn in_target_space(s: &Shared, target: InstanceId, args: &Args) -> mlua::Result<Try> {
    let texture = image::given(s, args.get(1), 1)?;
    let transfer = match instance_of(args.get(2)) {
        Some(id) if s.model.borrow().is_a(id, CLASS) == Ok(true) => id,
        None if args.get(2).is_nil() => return missing(2),
        _ => return cannot_cast(args.get(2), CLASS),
    };
    Ok(single(move |lua, s| {
        let part = part_of(s, target)?;
        if part_under(&s.model.borrow(), transfer) != Some(part) {
            return fail("the WrapTextureTransfer has to be in a Decal of the same MeshPart");
        }
        let Some(made) = Inputs::of(s, part, Some(transfer))?.transfer(s)? else {
            return Ok(None);
        };
        let of_cage: Vec<_> = made.mesh.vertices.iter().map(|vertex| vertex.uv).collect();
        let to = image::carry(s, texture, &made, &of_cage, &made.own)?;
        s.instance(lua, to).map(Some)
    }))
}

/// What a `WrapTextureTransfer` has prepared, and what of.
#[derive(Default)]
struct Prepared(RefCell<Option<(Inputs, Rc<Mesh>)>>);

/// What a transfer in the tree is of now.
fn inputs(s: &Shared, transfer: InstanceId) -> mlua::Result<Inputs> {
    let part = {
        let model = s.model.borrow();
        let is_there = model.is_descendant_of(transfer, model.root()) == Ok(true);
        part_under(&model, transfer).filter(|_| is_there)
    };
    match part {
        Some(part) => Inputs::of(s, part, Some(transfer)),
        None => fail(
            "a WrapTextureTransfer has to be in a Decal in a MeshPart of the game to be prepared",
        ),
    }
}

/// `WrapTextureTransfer:PrepareProjectionMeshDataAsync()`.
fn preparing(transfer: InstanceId) -> Try {
    let first: RefCell<Option<Inputs>> = RefCell::new(None);
    Box::new(move |_, s| {
        let now = inputs(s, transfer)?;
        if *first.borrow_mut().get_or_insert_with(|| now.clone()) != now {
            return fail("what the WrapTextureTransfer is of changed while it was prepared");
        }
        let kept: Rc<Prepared> = or_fail(s.model.borrow().attached(transfer))?;
        if !matches!(&*kept.0.borrow(), Some((of, _)) if *of == now) {
            let Some(made) = now.transfer(s)? else {
                return Ok(None);
            };
            kept.0.replace(Some((now, Rc::new(made.mesh))));
        }
        Ok(Some(mlua::MultiValue::new()))
    })
}

/// The mesh a transfer has prepared, in the space of its part, with the cage's image
/// coordinates.
pub(super) fn prepared(s: &Shared, transfer: InstanceId) -> mlua::Result<Rc<Mesh>> {
    let kept: Rc<Prepared> = or_fail(s.model.borrow().attached(transfer))?;
    let kept = kept.0.borrow();
    let Some((of, mesh)) = &*kept else {
        return fail("the WrapTextureTransfer has no projection data prepared");
    };
    match inputs(s, transfer) {
        Ok(now) if now == *of => Ok(mesh.clone()),
        _ => fail("what the WrapTextureTransfer is of has changed since it was prepared"),
    }
}
