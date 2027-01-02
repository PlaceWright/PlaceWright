//! Makes each union of a place into a mesh.
//!
//! A union keeps the parts it was made of, in its `ChildData2` or `ChildData`: a small
//! model file, as a [public study of saved
//! files](https://devforum.roblox.com/t/solid-modeling-serialization-format-unofficial-spec/4510356)
//! found. A union that was uploaded names an asset that holds the same. The parts are
//! put together again here, with [solids of our own](placewright_solid). The mesh
//! the file also keeps is scrambled and nobody has published how, so it is left alone.

use std::collections::HashMap;
use std::rc::Rc;

use placewright_core::{union, ClassDb, DataModel, InstanceId, Reader, Value};
use placewright_mesh::{Join, Solid};
use placewright_pack::{ids, Hash};
use placewright_solid::{color_of, fills, is_negated, Form, TOO_MANY};

use crate::{detect, load_model, Format};

/// Where a union keeps its parts, the newer property first.
const PARTS: [&str; 2] = ["ChildData2", "ChildData"];

/// What a union keeps that is of no use once it is a mesh, and all of which would be
/// sent to every player.
const SPENT: [&str; 7] = [
    "ChildData2",
    "ChildData",
    "MeshData2",
    "MeshData",
    "PhysicsData",
    "PhysicalConfigData",
    "AeroMeshData",
];

/// How deep unions of unions are followed.
const DEEPEST: usize = 24;

/// How far the box round a union's parts may be from the size its file says it was made
/// at, as a share of that size, and in studs. A round thing here has flat sides of its
/// own number, so the two are seldom quite the same.
const NEAR: (f32, f32) = (0.03, 0.05);

const LEVEL: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// What a place's unions were made into.
#[derive(Debug, Default)]
pub struct Unions {
    /// Each mesh as a mesh file, under the content id its unions name.
    pub meshes: Vec<(String, Vec<u8>)>,
    /// The unions left as their boxes: each one's full name, and why.
    pub boxes: Vec<(String, String)>,
}

/// Whether a place file may hold a union, told without reading it: only one written as
/// text can be told to hold none.
pub fn may_hold_unions(bytes: &[u8]) -> bool {
    const CLASS: &[u8] = b"Operation\"";
    detect(bytes) != Some(Format::Xml) || bytes.windows(CLASS.len()).any(|at| at == CLASS)
}

/// The name of the mesh a union was made into and how many triangles it has, or why it was
/// not.
type Made = Result<(String, i64), String>;

/// Makes every union of a tree into a mesh and has it name that. `asset` gives the
/// bytes of an asset by the reference a place has to it, if there are any.
pub fn make_unions(model: &mut DataModel, asset: &dyn Fn(&str) -> Option<Vec<u8>>) -> Unions {
    let mut maker = Maker {
        classes: model.class_db().clone(),
        asset,
        known: HashMap::new(),
    };
    let mut unions = Unions::default();
    let mut made: HashMap<Rc<[u8]>, Made> = HashMap::new();
    let all = model.descendants(model.root()).unwrap_or_default();
    for id in all {
        if model.is_a(id, union::CLASS) != Ok(true) {
            continue;
        }
        let of = model.read(id);
        if is_made(of) {
            continue;
        }
        let mesh = maker.parts_of(of).and_then(|parts| {
            let kind = kind_of(of);
            // The same parts, crossed and not joined, are another solid.
            let key: Rc<[u8]> = [&[kind as u8], &*parts].concat().into();
            let stated = of
                .finite_vector("InitialSize")
                .filter(|_| of.stored("InitialSize").is_some());
            let known = made.entry(key).or_insert_with(|| {
                let solid = maker.join(&parts, kind, 0)?;
                agrees(&solid, stated)?;
                let mesh = solid.merged().into_mesh();
                let bytes = mesh.write();
                let name = ids::union(&Hash::of(&bytes));
                if !unions.meshes.iter().any(|(known, _)| *known == name) {
                    unions.meshes.push((name.clone(), bytes));
                }
                Ok((name, mesh.triangles.len() as i64))
            });
            known.clone()
        });
        for name in SPENT {
            if model.read(id).stored(name).is_some() {
                let none = Value::Bytes(Rc::from([]));
                let _ = model.set_unchecked(id, name, none);
            }
        }
        match mesh {
            Ok((name, triangles)) => {
                let content = Value::Content(Some(name.into()));
                let _ = model.set_unchecked(id, union::MESH, content);
                let _ = model.set_unchecked(id, "TriangleCount", Value::Int(triangles));
            }
            Err(why) => {
                let _ = model.set_unchecked(id, union::MESH, Value::Content(None));
                let name = model.full_name(id).unwrap_or_default();
                unions.boxes.push((name, why));
            }
        }
    }
    model.take_pending();
    unions
}

/// Whether a union is a mesh already, as in a tree that is a copy of one whose unions were
/// made, and has nothing left to be made from.
fn is_made(of: Reader<'_>) -> bool {
    let parts = PARTS.iter().filter_map(|name| of.stored(name));
    let keeps_parts = parts.into_iter().any(|parts| match parts {
        Value::Bytes(bytes) => !bytes.is_empty(),
        _ => true,
    });
    let mesh = of.content(union::MESH);
    !keeps_parts && mesh.is_some_and(|mesh| ids::is_union(&mesh))
}

/// The assets that unions need beside the file they are in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Needed {
    /// References to those that hold the parts of a union.
    pub parts: Vec<String>,
    /// References to the meshes among their parts.
    pub meshes: Vec<String>,
}

/// The assets that the unions in a model file need, those of a union's asset among them.
/// None for a file that cannot be read, or that holds no union.
pub fn needed_by_unions(bytes: &[u8]) -> Needed {
    let classes = Rc::new(placewright_classdata::class_db());
    let Ok((tree, top, _)) = load_model(bytes, &classes) else {
        return Needed::default();
    };
    needed(&tree, &tree.descendants(top).unwrap_or_default())
}

/// The assets that the parts a place keeps of one of its unions need.
pub fn needed_by_union(model: &DataModel, id: InstanceId) -> Needed {
    match held(model.read(id)) {
        Some(_) => needed(model, &[id]),
        None => Needed::default(),
    }
}

fn needed(model: &DataModel, of: &[InstanceId]) -> Needed {
    let mut found = Needed::default();
    let mut waiting: Vec<_> = of.iter().filter_map(|id| held(model.read(*id))).collect();
    let name = |found: &mut Needed, of: Reader<'_>| {
        if held(of).is_some() {
            return;
        }
        if of.is(union::CLASS) {
            found
                .parts
                .extend(of.content(union::MESH).map(|n| n.to_string()));
        } else if of.is("MeshPart") {
            found
                .meshes
                .extend(of.content("MeshContent").map(|n| n.to_string()));
        }
    };
    for id in of.iter().filter(|id| model.read(**id).is(union::CLASS)) {
        name(&mut found, model.read(*id));
    }
    for _ in 0..DEEPEST {
        for bytes in std::mem::take(&mut waiting) {
            let Ok((tree, top, _)) = load_model(&bytes, model.class_db()) else {
                continue;
            };
            for id in tree.descendants(top).unwrap_or_default() {
                name(&mut found, tree.read(id));
                waiting.extend(held(tree.read(id)));
            }
        }
    }
    for names in [&mut found.parts, &mut found.meshes] {
        names.sort();
        names.dedup();
    }
    found
}

/// The model file of a union's parts that an instance holds itself.
fn held(of: Reader<'_>) -> Option<Rc<[u8]>> {
    let bytes = PARTS.iter().filter_map(|name| of.bytes(name));
    // The newer property has been seen to hold something else.
    bytes.into_iter().find(|bytes| detect(bytes).is_some())
}

/// Whether a solid is as large as the file says its union was made.
fn agrees(solid: &Solid, stated: Option<[f32; 3]>) -> Result<(), String> {
    let (low, high) = solid.bounds();
    let size = [0, 1, 2].map(|axis| (high[axis] - low[axis]) as f32);
    let near =
        |axis: usize, stated: f32| (size[axis] - stated).abs() <= NEAR.1.max(stated.abs() * NEAR.0);
    match stated {
        Some(stated) if !(0..3).all(|axis| near(axis, stated[axis])) => Err(format!(
            "its parts make a solid of {size:.2?} studs, and the place says it is {stated:.2?}"
        )),
        _ => Ok(()),
    }
}

/// How the parts of a union are put together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Joined,
    Crossed,
    /// Joined, and what is made is cut out of others.
    Negative,
}

fn kind_of(of: Reader<'_>) -> Kind {
    if of.is("IntersectOperation") {
        Kind::Crossed
    } else if of.is("NegateOperation") {
        Kind::Negative
    } else {
        Kind::Joined
    }
}

struct Maker<'a> {
    classes: Rc<ClassDb>,
    asset: &'a dyn Fn(&str) -> Option<Vec<u8>>,
    /// The meshes of the `MeshPart`s in unions, by name.
    known: HashMap<Rc<str>, Result<Solid, String>>,
}

impl Maker<'_> {
    /// The model file of the parts a union is made of.
    fn parts_of(&self, of: Reader<'_>) -> Result<Rc<[u8]>, String> {
        if let Some(bytes) = held(of) {
            return Ok(bytes);
        }
        let Some(name) = of.content(union::MESH) else {
            return Err("the place does not hold the parts it is made of".to_owned());
        };
        let bytes = (self.asset)(&name).ok_or_else(|| {
            format!("its parts are in the asset {name}, which the game does not have")
        })?;
        let (tree, top) = self.open(&bytes)?;
        let inside = tree.descendants(top).unwrap_or_default();
        let found = inside.into_iter().find_map(|id| held(tree.read(id)));
        found.ok_or_else(|| format!("the asset {name} holds no parts of a union"))
    }

    /// Reads a model file into a tree of its own, in an instance of it.
    fn open(&self, bytes: &[u8]) -> Result<(DataModel, InstanceId), String> {
        let (tree, top, _) = load_model(bytes, &self.classes)
            .map_err(|why| format!("its parts cannot be read: {why}"))?;
        Ok((tree, top))
    }

    /// Puts the parts in a model file together.
    fn join(&mut self, parts: &[u8], kind: Kind, deep: usize) -> Result<Solid, String> {
        if deep >= DEEPEST {
            return Err("it is made of unions of unions too deep".to_owned());
        }
        let (tree, top) = self.open(parts)?;
        let (mut whole, mut cut) = (Vec::new(), Vec::new());
        let mut left = tree.children(top).unwrap_or_default();
        // The one part of a negative still says how it was turned in the place. The
        // negative is turned so too, and its size is that of the part before it was turned.
        let as_it_is = kind == Kind::Negative && left.len() == 1;
        left.reverse();
        while let Some(id) = left.pop() {
            let of = tree.read(id);
            if !of.is("BasePart") {
                // A model of them, of which there is one in some files.
                left.extend(tree.children(id).unwrap_or_default().into_iter().rev());
                continue;
            }
            let mut solid = self.part(of, deep)?;
            if !as_it_is {
                let place = of.cframe("CFrame").ok_or("one of its parts is nowhere")?;
                solid = solid.placed([1.0; 3], place.rotation, place.position);
            }
            if is_negated(of) {
                cut.push(solid);
            } else {
                whole.push(solid);
            }
        }
        let how = match kind {
            Kind::Joined | Kind::Negative => Join::Union,
            Kind::Crossed => Join::Intersect,
        };
        if whole.is_empty() && kind == Kind::Negative {
            // Negatives put together are a negative of them all.
            whole = std::mem::take(&mut cut);
        }
        if whole.is_empty() {
            return Err("the place holds none of the parts it is made of".to_owned());
        }
        let mut solid = Solid::all(whole, how).ok_or(TOO_MANY)?;
        if !cut.is_empty() {
            let cut = Solid::all(cut, Join::Union).ok_or(TOO_MANY)?;
            solid = solid.join(&cut, Join::Subtract).ok_or(TOO_MANY)?;
        }
        if solid.is_empty() {
            return Err("nothing is left of its parts".to_owned());
        }
        Ok(solid)
    }

    /// One part of a union, about its own middle and not turned.
    fn part(&mut self, of: Reader<'_>, deep: usize) -> Result<Solid, String> {
        let size = of
            .finite_vector("Size")
            .ok_or("one of its parts has no size")?;
        Ok(if of.is(union::CLASS) {
            let parts = self.parts_of(of)?;
            let kind = kind_of(of);
            let solid = self.join(&parts, kind, deep + 1)?;
            let solid = if of.flag("UsePartColor", false) {
                solid.colored(color_of(of))
            } else {
                solid
            };
            // A negative is as large as its part, which may look smaller than it is, as
            // with a cylinder in it: what it holds is not drawn out to that size.
            let first = of
                .finite_vector("InitialSize")
                .filter(|_| kind == Kind::Negative && of.stored("InitialSize").is_some())
                .filter(|first| first.iter().all(|side| *side > 0.0));
            match first {
                Some(first) => {
                    let stretch = [0, 1, 2].map(|axis| size[axis] / first[axis]);
                    solid.placed(stretch, LEVEL, [0.0; 3])
                }
                None => fills(&solid, size),
            }
        } else if of.is("MeshPart") {
            let solid = self.mesh(of)?;
            fills(&solid.colored(color_of(of)), size)
        } else {
            Form::of(of, size)?.solid().colored(color_of(of))
        })
    }

    fn mesh(&mut self, of: Reader<'_>) -> Result<Solid, String> {
        let name = of
            .content("MeshContent")
            .ok_or("one of its parts is a mesh that is not named")?;
        let asset = self.asset;
        let known = self.known.entry(name).or_insert_with_key(|name| {
            let bytes = asset(name).ok_or_else(|| {
                format!("one of its parts is the mesh {name}, which the game does not have")
            })?;
            let mesh = placewright_mesh::read(&bytes)
                .map_err(|why| format!("one of its parts is the mesh {name}: {why}"))?;
            Ok(Solid::of_mesh(&mesh, [255; 3]))
        });
        known.clone()
    }
}
