//! Reads the instance tree into the plain data the renderer draws.
//!
//! The renderer knows nothing of instances and the core knows nothing of drawing; this
//! crate is where the two meet. It also makes the [stand-in images](placeholders) drawn
//! until the real ones exist, and [feeds](images::ImageFeed) a renderer the images a
//! picture names from the game's pack.
//!
//! This crate is client-safe: no files, threads or clocks.

pub mod effects;
pub mod gui;
mod lighting;
mod parts;
mod pictures;
pub mod terrain;

pub use pictures::{avatar, cursors, images, placeholders};

pub use effects::EffectsCache;
pub use lighting::post::post;
pub use lighting::{lighting, moon_direction, sun_direction};
pub use terrain::TerrainCache;

use std::rc::Rc;

use placewright_core::part::PartShape;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::{
    Block, Camera, Color, Face, Finish, Highlight, Material, Model, Shape, Surface, Tiling,
    Transform, Vignette,
};

use parts::{constraints, highlights, models};

/// Every part under `Workspace`, as a block to draw, in tree order.
///
/// A part is any instance of a class derived from `BasePart`, however deep, except the
/// terrain. Each is drawn as its [shape](PartShape): a block, a ball, a cylinder, a
/// wedge or a corner wedge, a ball or a cylinder as wide as its shortest side allows.
/// A ball and a cylinder show no surface types. One that holds a `SpecialMesh` whose
/// `MeshType` is `Head` or `Torso` is drawn as a head, or as a block with bevelled
/// edges, as large as the part times the mesh's `Scale` and moved by its `Offset`. A
/// `MeshPart` that names a mesh, and a part whose `SpecialMesh` names one, are drawn as
/// that mesh. Its `Decal` and `Texture` children that name an image become the block's
/// surfaces. A `ForceField` that shows is drawn as a
/// [glowing ball](FORCE_FIELD_SIZE) round what it protects. A constraint or an
/// attachment whose `Visible` is on is drawn as blocks of its own, after them all.
pub fn blocks(model: &DataModel) -> Vec<Block> {
    blocks_and_highlights(model).0
}

/// The [`blocks`], and the `Highlight`s that show, each with which of the blocks it
/// marks. A part in a highlighted model, in another highlighted model or highlighted
/// itself, is marked by the innermost alone.
pub fn blocks_and_highlights(model: &DataModel) -> (Vec<Block>, Vec<Highlight>) {
    let Some(workspace) = model.service("Workspace") else {
        return Default::default();
    };
    let mut blocks = Vec::new();
    let mut highlights = highlights::Highlights::read(model);
    let all = model.descendants(workspace).unwrap_or_default();
    for &id in &all {
        if let Some(part) = block(model, id) {
            highlights.note(model, id, blocks.len());
            blocks.push(part);
        } else {
            blocks.extend(force_field(model, id));
        }
    }
    for id in all {
        constraints::draw(model, id, &mut blocks);
    }
    (blocks, highlights.into_list())
}

/// The red that flashes over the edges of the picture as the local player's character
/// dies. `dying` is how strong the flash is now, from 0 to 1; at 0 there is none.
pub fn death_vignette(dying: f32) -> Option<Vignette> {
    (dying > 0.0).then(|| Vignette {
        color: DEATH_RED,
        strength: DEATH_STRENGTH * dying.min(1.0),
    })
}

const DEATH_RED: Color = Color::new(0.78, 0.08, 0.1);
/// How much of the red a corner of the picture takes once the death has taken hold.
const DEATH_STRENGTH: f32 = 0.65;

/// How wide the glow of a `ForceField` round a character is, in studs, and its colour.
pub const FORCE_FIELD_SIZE: f32 = 7.0;
const FORCE_FIELD_COLOR: Color = Color::new(0.3, 0.5, 1.0);
/// How much wider than a lone part's longest side the glow round it is.
const FORCE_FIELD_MARGIN: f32 = 1.5;

/// The glow of a `ForceField` whose `Visible` is true: a pale blue ball round what it
/// protects. In a model that is the part named `HumanoidRootPart`, or failing that
/// its first part; in a part, the part itself, with a ball wide enough to hold it.
fn force_field(model: &DataModel, id: InstanceId) -> Option<Block> {
    if !model.is_a(id, "ForceField").unwrap_or(false)
        || model.get(id, "Visible") == Ok(Value::Bool(false))
    {
        return None;
    }
    let is_part = |id: InstanceId| model.is_a(id, "BasePart").unwrap_or(false);
    let parent = model.parent(id).ok()??;
    let (part, width) = if is_part(parent) {
        let Value::Vector3(size) = model.get(parent, "Size").ok()? else {
            return None;
        };
        let longest = size.iter().fold(0.0_f32, |a, b| a.max(b.abs()));
        (parent, longest * FORCE_FIELD_MARGIN)
    } else {
        let root = model.find_first_child(parent, "HumanoidRootPart").ok()?;
        let part = root.filter(|root| is_part(*root)).or_else(|| {
            let children = model.children(parent).unwrap_or_default();
            children.into_iter().find(|child| is_part(*child))
        })?;
        (part, FORCE_FIELD_SIZE)
    };
    Some(Block {
        transform: Transform {
            rotation: Transform::IDENTITY.rotation,
            ..transform(model, part)?
        },
        size: [width; 3],
        shape: Shape::Bevelled,
        // A cube rounded by half its side is a ball.
        bevel: width / 2.0,
        color: FORCE_FIELD_COLOR,
        transparency: 0.0,
        cast_shadow: false,
        material: Material::ForceField,
        finish: [Finish::Smooth; 6],
        surfaces: Vec::new(),
        model: None,
    })
}

/// The camera `Workspace.CurrentCamera` names, if there is one.
pub fn camera(model: &DataModel) -> Option<Camera> {
    let workspace = model.service("Workspace")?;
    let Value::Instance(Some(id)) = model.get(workspace, "CurrentCamera").ok()? else {
        return None;
    };
    Some(Camera {
        transform: transform(model, id)?,
        field_of_view: number(model, id, "FieldOfView").unwrap_or(Camera::default().field_of_view),
    })
}

fn block(model: &DataModel, id: InstanceId) -> Option<Block> {
    let is = |class: &str| model.is_a(id, class).unwrap_or(false);
    if !is("BasePart") || is("Terrain") {
        return None;
    }
    let Value::Vector3(whole) = model.get(id, "Size").ok()? else {
        return None;
    };
    let material = material(model, id);
    let mut transform = transform(model, id)?;
    let part = PartShape::of(model, id);
    let mut size = part.extent(whole);
    let mut shape = match part {
        PartShape::Block => Shape::Block,
        PartShape::Ball => Shape::Ball,
        PartShape::Cylinder => Shape::Cylinder,
        PartShape::Wedge => Shape::Wedge,
        PartShape::CornerWedge => Shape::CornerWedge,
    };
    let mut bevel = 0.0;
    let mut custom = None;
    if is("MeshPart") {
        custom = models::of_mesh_part(model, id);
    } else if let Some((mesh, file)) = file_mesh(model, id) {
        custom = Some(file);
        if let Ok(Value::Vector3(scale)) = model.get(mesh, "Scale") {
            size = scale;
        }
        if let Ok(Value::Vector3(offset)) = model.get(mesh, "Offset") {
            transform.position = transform.point_to_world(offset);
        }
    } else if let Some((mesh, shaped)) = shaping_mesh(model, id) {
        // A mesh fills the part's whole box, whatever the part's own shape.
        size = whole;
        shape = shaped;
        if let Ok(Value::Vector3(scale)) = model.get(mesh, "Scale") {
            size = [size[0] * scale[0], size[1] * scale[1], size[2] * scale[2]];
        }
        if let Ok(Value::Vector3(offset)) = model.get(mesh, "Offset") {
            transform.position = transform.point_to_world(offset);
        }
        if shape == Shape::Bevelled {
            let shortest = size.iter().fold(f32::INFINITY, |a, b| a.min(b.abs()));
            bevel = BEVEL.min(shortest * BEVEL_SHARE);
        }
    }
    Some(Block {
        transform,
        size,
        shape,
        bevel,
        color: color(model, id, "Color").unwrap_or(Color::WHITE),
        transparency: transparency(model, id),
        cast_shadow: !matches!(model.get(id, "CastShadow"), Ok(Value::Bool(false))),
        material,
        finish: if matches!(shape, Shape::Ball | Shape::Cylinder) {
            [Finish::Smooth; 6]
        } else {
            finish(model, id, material)
        },
        surfaces: model
            .children(id)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|child| surface(model, child))
            .collect(),
        model: custom,
    })
}

/// The radius the edges of a bevelled part are rounded with, in studs, and the most
/// that may be as a share of the part's shortest side.
pub const BEVEL: f32 = 0.08;
const BEVEL_SHARE: f32 = 0.2;

/// The part's first `SpecialMesh` child and the shape it gives the part: a head for
/// a `MeshType` of `Head`, a bevelled block for `Torso`.
fn shaping_mesh(model: &DataModel, id: InstanceId) -> Option<(InstanceId, Shape)> {
    match special_mesh(model, id)? {
        (mesh, kind) if &*kind == "Head" => Some((mesh, Shape::Head)),
        (mesh, kind) if &*kind == "Torso" => Some((mesh, Shape::Bevelled)),
        _ => None,
    }
}

/// The part's first `SpecialMesh` child, if it draws a mesh file, with what it draws.
fn file_mesh(model: &DataModel, id: InstanceId) -> Option<(InstanceId, Box<Model>)> {
    let (mesh, kind) = special_mesh(model, id)?;
    (&*kind == "FileMesh").then_some(())?;
    Some((mesh, models::of_file_mesh(model, mesh)?))
}

/// The part's first `SpecialMesh` child and the name of its `MeshType`.
fn special_mesh(model: &DataModel, id: InstanceId) -> Option<(InstanceId, Rc<str>)> {
    let mesh = model.find_first_child_of_class(id, "SpecialMesh").ok()??;
    let Value::Enum(item) = model.get(mesh, "MeshType").ok()? else {
        return None;
    };
    let item = model.class_db().enum_item("MeshType", item.value)?;
    Some((mesh, item.name.as_ref().into()))
}

/// What a part is made of: the item of the `Material` enum its `Material` names. A
/// part with no `Material`, or one the renderer has no look for, is plastic.
fn material(model: &DataModel, id: InstanceId) -> Material {
    let Ok(Value::Enum(item)) = model.get(id, "Material") else {
        return Material::Plastic;
    };
    model
        .class_db()
        .enum_item("Material", item.value)
        .and_then(|item| Material::named(&item.name))
        .unwrap_or_default()
}

/// The properties that hold a part's surface types, in the order of [`Face::ALL`].
const SURFACE_PROPERTIES: [&str; 6] = [
    "RightSurface",
    "TopSurface",
    "BackSurface",
    "LeftSurface",
    "BottomSurface",
    "FrontSurface",
];

/// What is moulded into each face of a part. Only plastic shows its surface types, as
/// in Studio; on every other material the faces are smooth.
fn finish(model: &DataModel, id: InstanceId, material: Material) -> [Finish; 6] {
    let mut finish = [Finish::Smooth; 6];
    if material != Material::Plastic {
        return finish;
    }
    for (face, property) in SURFACE_PROPERTIES.into_iter().enumerate() {
        if let Ok(Value::Enum(item)) = model.get(id, property) {
            let name = model.class_db().enum_item("SurfaceType", item.value);
            finish[face] = finish_named(name.map_or("", |item| &item.name));
        }
    }
    finish
}

/// The finish an item of the `SurfaceType` enum draws as. Glue and weld look alike.
/// The hinge and the two motors show a pin, which is not drawn.
pub fn finish_named(surface_type: &str) -> Finish {
    match surface_type {
        "Studs" => Finish::Studs,
        "Inlet" => Finish::Inlets,
        "Universal" => Finish::Universal,
        "Glue" | "Weld" => Finish::Grooves,
        _ => Finish::Smooth,
    }
}

fn surface(model: &DataModel, id: InstanceId) -> Option<Surface> {
    let is = |class: &str| model.is_a(id, class).unwrap_or(false);
    // A `Texture` is a `Decal` that repeats.
    if !is("Decal") {
        return None;
    }
    let Value::Content(Some(image)) = model.get(id, "TextureContent").ok()? else {
        return None;
    };
    let Value::Enum(face) = model.get(id, "Face").ok()? else {
        return None;
    };
    let tiling = if is("Texture") {
        let studs = |name: &str| number(model, id, name);
        Tiling::Repeat {
            studs_per_tile: [studs("StudsPerTileU")?, studs("StudsPerTileV")?],
            offset_studs: [
                studs("OffsetStudsU").unwrap_or(0.0),
                studs("OffsetStudsV").unwrap_or(0.0),
            ],
        }
    } else {
        Tiling::Stretch
    };
    Some(Surface {
        face: face_of(face.value)?,
        image,
        tiling,
        tint: color(model, id, "Color3").unwrap_or(Color::WHITE),
        transparency: transparency(model, id),
    })
}

/// The face an item of the `NormalId` enum names, by its number.
pub fn face_of(normal_id: u32) -> Option<Face> {
    Face::ALL.get(normal_id as usize).copied()
}

/// How see-through a part or a decal is drawn: its `Transparency`, and over that its
/// `LocalTransparencyModifier`, which hides it on this client alone. The modifier
/// takes its share of what the transparency lets through.
fn transparency(model: &DataModel, id: InstanceId) -> f32 {
    let own = number(model, id, "Transparency").unwrap_or(0.0);
    let local = number(model, id, "LocalTransparencyModifier").unwrap_or(0.0);
    if local <= 0.0 {
        return own;
    }
    1.0 - (1.0 - own.clamp(0.0, 1.0)) * (1.0 - local.clamp(0.0, 1.0))
}

fn transform(model: &DataModel, id: InstanceId) -> Option<Transform> {
    match model.get(id, "CFrame").ok()? {
        Value::CFrame(cframe) => Some(Transform {
            position: cframe.position,
            rotation: cframe.rotation,
        }),
        _ => None,
    }
}

fn color(model: &DataModel, id: InstanceId, property: &str) -> Option<Color> {
    match model.get(id, property).ok()? {
        Value::Color3([r, g, b]) => Some(Color::new(r, g, b)),
        _ => None,
    }
}

fn number(model: &DataModel, id: InstanceId, property: &str) -> Option<f32> {
    match model.get(id, property).ok()? {
        Value::Number(number) => Some(number as f32),
        Value::Int(number) => Some(number as f32),
        _ => None,
    }
}
