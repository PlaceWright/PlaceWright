//! The parts solid modelling makes.

use placewright_core::made::{off_centre, Made as Store};
use placewright_core::value::CFrame;
use placewright_core::{union, DataModel, InstanceId, Value};
use placewright_mesh::{Join, Solid};

use crate::{Outcome, Piece, TOO_MANY};

/// What the [public guide](https://create.roblox.com/docs/parts/solid-modeling#behavior-details)
/// lists as passed on by the first part. Its colour goes on to a union alone.
const PASSED_ON: [&str; 8] = [
    "Material",
    "MaterialVariant",
    "Reflectance",
    "Transparency",
    "AudioCanCollide",
    "CanCollide",
    "Anchored",
    "CustomPhysicalProperties",
];

/// The same of a mesh to the meshes made of it: the image its coordinates are of.
const PASSED_ON_BY_MESHES: [&str; 2] = ["TextureContent", "DoubleSided"];

/// How far off the middle of its part a solid may be and be called in the middle, as a
/// share of its size.
const MIDDLE: f32 = 1e-5;

/// What the parts made are to be.
#[derive(Clone, Debug)]
pub struct Options {
    /// Items of `CollisionFidelity`, `RenderFidelity` and `FluidFidelity`; what the
    /// class starts with for one left out.
    pub collision: Option<Value>,
    pub render: Option<Value>,
    pub fluid: Option<Value>,
    /// Whether each body becomes a part of its own.
    pub split: bool,
    /// Whether each part keeps the frame of the first one, wherever its solid is in it,
    /// or stands about the middle of its solid.
    pub in_place: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            collision: None,
            render: None,
            fluid: None,
            split: true,
            in_place: true,
        }
    }
}

impl Options {
    /// Gives a new part the fidelities asked for.
    pub(crate) fn give(
        &self,
        set: &mut dyn FnMut(&str, Value) -> Result<(), String>,
    ) -> Result<(), String> {
        let fidelities = [
            ("CollisionFidelity", &self.collision),
            ("RenderFidelity", &self.render),
            ("FluidFidelity", &self.fluid),
        ];
        for (name, value) in fidelities {
            if let Some(value) = value {
                set(name, value.clone())?;
            }
        }
        Ok(())
    }
}

/// A part made, and the number of what it was made of, from zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Made {
    pub part: InstanceId,
    pub index: usize,
}

/// What the parts made take from the first of those they are made of.
#[derive(Clone, Debug)]
pub(crate) struct Look {
    frame: CFrame,
    properties: Vec<(&'static str, Value)>,
}

impl Look {
    pub(crate) fn of(model: &DataModel, part: InstanceId, as_mesh: bool) -> Look {
        let read = model.read(part);
        let own: &[&str] = if !as_mesh {
            &["Color"]
        } else if read.is("MeshPart") {
            &PASSED_ON_BY_MESHES
        } else {
            &[]
        };
        let names = PASSED_ON.iter().chain(own);
        let properties = names.filter_map(|name| Some((*name, read.value(name)?)));
        Look {
            frame: read.cframe("CFrame").unwrap_or(CFrame::IDENTITY),
            properties: properties.collect(),
        }
    }

    pub(crate) fn at(self, frame: CFrame) -> Look {
        Look { frame, ..self }
    }
}

/// The class a solid is made into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    Union,
    Intersect,
    Mesh,
}

/// Makes the part a solid is, as the first part's frame sees it, with no parent.
pub(crate) fn part_of(
    model: &mut DataModel,
    store: &Store,
    solid: Solid,
    class: Class,
    look: &Look,
    options: &Options,
) -> Result<InstanceId, String> {
    let (low, high) = solid.bounds();
    let size = [0, 1, 2].map(|axis| (high[axis] - low[axis]) as f32);
    let middle = [0, 1, 2].map(|axis| ((low[axis] + high[axis]) / 2.0) as f32);
    let mesh = match class {
        Class::Mesh => solid.into_own_mesh(),
        Class::Union | Class::Intersect => solid.into_mesh(),
    };
    let file = store.add(mesh.write());
    let share = [0, 1, 2].map(|axis| middle[axis] / size[axis].max(f32::MIN_POSITIVE));
    let is_off = options.in_place && share.iter().any(|n| n.abs() > MIDDLE);
    let (name, frame) = if is_off {
        (off_centre(&file, share), look.frame)
    } else {
        let at = look.frame.point_to_world(middle);
        (file, look.frame.with_position(at))
    };
    let (class, called) = match class {
        Class::Union => ("UnionOperation", Some("Union")),
        Class::Intersect => ("IntersectOperation", Some("Intersect")),
        Class::Mesh => ("MeshPart", None),
    };
    let failed = |why: placewright_core::Error| why.to_string();
    let part = model.create(class).map_err(failed)?;
    let mut set = |name: &str, value: Value| model.set_unchecked(part, name, value).map_err(failed);
    for (name, value) in &look.properties {
        set(name, value.clone())?;
    }
    if let Some(called) = called {
        set("Name", Value::string(called))?;
        set(union::MESH, Value::Content(Some(name)))?;
        set("TriangleCount", Value::Int(mesh.triangles.len() as i64))?;
    } else {
        // Its faces have the colours, which its own would tint.
        set("Color", Value::Color3([1.0; 3]))?;
        set("MeshContent", Value::Content(Some(name)))?;
    }
    set("InitialSize", Value::Vector3(size))?;
    set("Size", Value::Vector3(size))?;
    set("CFrame", Value::CFrame(frame))?;
    options.give(&mut set)?;
    Ok(part)
}

/// What one operation does.
#[derive(Clone, Debug)]
enum Task {
    /// The first of the parts with the others.
    Join(Join),
    /// Each part by itself, into its bodies.
    Split,
    /// The first part drawn through these places.
    Sweep(Vec<CFrame>),
}

/// An operation with all it needs of the tree, which it may have to wait for a mesh to
/// do.
#[derive(Clone, Debug)]
pub struct Work {
    pieces: Vec<(Piece, Look)>,
    task: Task,
    options: Options,
}

impl Work {
    /// Joins, cuts or crosses a part with others.
    pub fn join(
        model: &DataModel,
        main: InstanceId,
        others: &[InstanceId],
        how: Join,
        options: Options,
    ) -> Result<Work, String> {
        let ids = || [main].into_iter().chain(others.iter().copied());
        let as_mesh = ids().any(|id| model.read(id).is("MeshPart"));
        Work::new(model, ids(), as_mesh, Task::Join(how), options)
    }

    /// Takes each of some parts apart into its bodies.
    pub fn split(
        model: &DataModel,
        parts: &[InstanceId],
        options: Options,
    ) -> Result<Work, String> {
        for part in parts {
            let of = model.read(*part);
            if !(of.is("MeshPart") || of.is(union::CLASS)) || of.is("NegateOperation") {
                let name = of.text("Name").unwrap_or_default();
                return Err(format!("{name} is not a union or a mesh to split apart"));
            }
        }
        let options = Options {
            split: true,
            ..options
        };
        Work::new(model, parts.iter().copied(), false, Task::Split, options)
    }

    /// Draws a part through a row of places.
    pub fn sweep(
        model: &DataModel,
        part: InstanceId,
        through: Vec<CFrame>,
        options: Options,
    ) -> Result<Work, String> {
        if through.is_empty() {
            return Err("there are no CFrames to sweep the part through".to_owned());
        }
        let options = Options {
            split: false,
            in_place: false,
            ..options
        };
        Work::new(model, [part], true, Task::Sweep(through), options)
    }

    fn new(
        model: &DataModel,
        parts: impl IntoIterator<Item = InstanceId>,
        as_mesh: bool,
        task: Task,
        options: Options,
    ) -> Result<Work, String> {
        let pieces = parts.into_iter().map(|id| {
            let piece = Piece::of(model.read(id))?;
            let as_mesh = as_mesh || piece.is_mesh;
            Ok((piece, Look::of(model, id, as_mesh)))
        });
        Ok(Work {
            pieces: pieces.collect::<Result<_, String>>()?,
            task,
            options,
        })
    }

    /// Does it and makes the parts, none where nothing is left. The meshes of the pack it
    /// needs are asked for all at once, and until they have come it is to be run again.
    pub fn run(&self, model: &mut DataModel) -> Outcome<Vec<Made>> {
        let store = Store::of(model);
        store.tidy(model);
        let mut solids = Vec::new();
        let mut waits = false;
        let first = self.pieces.first().map(|(piece, _)| piece.frame);
        for (number, (piece, _)) in self.pieces.iter().enumerate() {
            let solid = match (&self.task, first) {
                (Task::Join(_), Some(main)) if number > 0 => piece.seen_from(&main, &store)?,
                _ => piece.solid(&store)?,
            };
            match solid {
                Some(solid) => solids.push(solid),
                None => waits = true,
            }
        }
        if waits {
            return Ok(None);
        }
        let mut made = Vec::new();
        for (solid, class, look, index) in self.make(solids)? {
            let bodies = if self.options.split {
                solid.split_whole()
            } else {
                vec![solid]
            };
            if matches!(self.task, Task::Split) && bodies.len() < 2 {
                continue;
            }
            for body in bodies.into_iter().filter(|body| !body.is_empty()) {
                let part = part_of(model, &store, body, class, &look, &self.options)?;
                made.push(Made { part, index });
            }
        }
        Ok(Some(made))
    }

    fn make(&self, solids: Vec<Solid>) -> Result<Vec<(Solid, Class, Look, usize)>, String> {
        let kind = |is_mesh: bool| if is_mesh { Class::Mesh } else { Class::Union };
        let Some((_, look)) = self.pieces.first() else {
            return Ok(Vec::new());
        };
        match &self.task {
            Task::Join(how) => {
                let class = match kind(self.pieces.iter().any(|(piece, _)| piece.is_mesh)) {
                    Class::Union if *how == Join::Intersect => Class::Intersect,
                    class => class,
                };
                let solid = self.joined(solids, *how)?;
                Ok(vec![(solid, class, look.clone(), 0)])
            }
            Task::Split => {
                let each = solids.into_iter().zip(&self.pieces).enumerate();
                let each = each.map(|(index, (solid, (piece, look)))| {
                    (solid, kind(piece.is_mesh), look.clone(), index)
                });
                Ok(each.collect())
            }
            Task::Sweep(through) => {
                let main = through[0];
                let places: Vec<_> = through
                    .iter()
                    .map(|place| {
                        let rotation = main.inverse().times(place).rotation;
                        (rotation, main.point_to_object(place.position))
                    })
                    .collect();
                let solid = solids[0].swept(&places).ok_or(TOO_MANY)?;
                Ok(vec![(solid, Class::Mesh, look.clone().at(main), 0)])
            }
        }
    }

    fn joined(&self, solids: Vec<Solid>, how: Join) -> Result<Solid, String> {
        let (mut whole, mut cut) = (Vec::new(), Vec::new());
        for (number, (solid, (piece, _))) in solids.into_iter().zip(&self.pieces).enumerate() {
            // Only the first part's image goes on.
            let solid = if number == 0 {
                solid
            } else {
                solid.without_image()
            };
            let cuts = match how {
                Join::Subtract => number > 0,
                Join::Union => piece.is_negated,
                Join::Intersect => false,
            };
            if cuts {
                cut.push(solid);
            } else {
                whole.push(solid);
            }
        }
        let how = match how {
            Join::Intersect => Join::Intersect,
            Join::Union | Join::Subtract => Join::Union,
        };
        let whole = Solid::all(whole, how).ok_or(TOO_MANY)?;
        if cut.is_empty() || whole.is_empty() {
            return Ok(whole.merged());
        }
        let cut = Solid::all(cut, Join::Union).ok_or(TOO_MANY)?;
        let left = whole.join(&cut, Join::Subtract).ok_or(TOO_MANY)?;
        Ok(left.merged())
    }
}
