//! Reads the instance tree into the plain data the renderer draws.
//!
//! The renderer knows nothing of instances and the core knows nothing of drawing; this
//! crate is where the two meet. It also makes the [stand-in images](placeholders) drawn
//! until the real ones exist, and [feeds](images::ImageFeed) a renderer the images a
//! picture names from the game's pack.
//!
//! This crate is client-safe: no files, threads or clocks.

mod adorn;
pub mod effects;
pub mod gui;
mod lighting;
mod parts;
mod pictures;
pub mod terrain;
mod viewports;

pub use pictures::{avatar, cursors, images, placeholders, wardrobe};

pub use adorn::Adornments;
pub use effects::EffectsCache;
pub use lighting::lighting;
pub use lighting::post::post;
pub use placewright_core::lighting::{moon_direction, sun_direction};
pub use terrain::TerrainCache;
pub use viewports::{viewports, Shown};

use std::rc::Rc;

use placewright_core::part::PartShape;
use placewright_core::streaming::{Distant, DistantPart};
use placewright_core::value::CFrame;
use placewright_core::workspace::current_camera;
use placewright_core::{DataModel, InstanceId, Reader};
use placewright_render::{
    Block, Camera, Color, Finish, Highlight, Material, Shape, Surface, Transform, Vignette,
};

use parts::look::{self, Variants};
pub use parts::look::{face_of, finish_named};
use parts::{clothing, constraints, highlights, made, models, worn};

/// Every part under `Workspace`, as a block to draw, in tree order.
///
/// A part is any instance of a class derived from `BasePart`, however deep, except the
/// terrain. Each is drawn as its [shape](PartShape): a block, a ball, a cylinder, a
/// wedge or a corner wedge, a ball or a cylinder as wide as its shortest side allows.
/// A ball and a cylinder show no surface types. One that holds a `SpecialMesh` whose
/// `MeshType` is `Head` or `Torso` is drawn as a head, or as a block with bevelled
/// edges, as large as the part times the mesh's `Scale` and moved by its `Offset`. A
/// `MeshPart` that names a mesh, and a part whose `SpecialMesh` names one, are drawn as
/// that mesh. A garment with cages is drawn as it is [fitted](parts::worn) to its wearer.
/// Its `Decal` and `Texture` children that name an image become the block's
/// surfaces. A `ForceField` that shows is drawn as a
/// [glowing ball](FORCE_FIELD_SIZE) round what it protects. A constraint or an
/// attachment whose `Visible` is on is drawn as blocks of its own, after them all, and so
/// is what [stands for](Distant) the parts a client of a streaming place does not have.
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
    let mut pins = Vec::new();
    let mut laid = Vec::new();
    let variants = Variants::default();
    let worn = worn::Worn::of(model);
    worn.refresh(model);
    let mut highlights = highlights::Highlights::read(model);
    let all = model.descendants(workspace).unwrap_or_default();
    for &id in &all {
        if let Some(part) = block(model, id, &variants, &worn) {
            highlights.note(model, id, blocks.len());
            look::pins(model, id, &part, &mut pins);
            laid.extend(look::laid(model, id, &part, &worn));
            blocks.push(part);
        } else {
            blocks.extend(force_field(model, id));
        }
    }
    blocks.append(&mut pins);
    blocks.append(&mut laid);
    if let Ok(distant) = model.attached::<Distant>(workspace) {
        blocks.extend(distant.0.borrow().iter().map(stand_in));
    }
    for id in all {
        constraints::draw(model, id, &mut blocks);
    }
    (blocks, highlights.into_list())
}

/// What stands for a part this client does not have.
fn stand_in(part: &DistantPart) -> Block {
    let [r, g, b] = part.color;
    Block {
        transform: placed(part.cframe),
        size: part.size,
        shape: shape_of(part.shape),
        bevel: 0.0,
        color: Color::new(r, g, b),
        transparency: 0.0,
        cast_shadow: false,
        faded_here: false,
        material: Material::default(),
        reflectance: 0.0,
        finish: [Finish::Smooth; 6],
        surfaces: Vec::new(),
        model: None,
    }
}

fn shape_of(part: PartShape) -> Shape {
    match part {
        PartShape::Block => Shape::Block,
        PartShape::Ball => Shape::Ball,
        PartShape::Cylinder => Shape::Cylinder,
        PartShape::Wedge => Shape::Wedge,
        PartShape::CornerWedge => Shape::CornerWedge,
    }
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
    if !model.is_a(id, "ForceField").unwrap_or(false) || !model.read(id).flag("Visible", true) {
        return None;
    }
    let is_part = |id: InstanceId| model.is_a(id, "BasePart").unwrap_or(false);
    let parent = model.parent(id).ok()??;
    let (part, width) = if is_part(parent) {
        let size = model.read(parent).vector("Size")?;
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
        faded_here: false,
        material: Material::ForceField,
        reflectance: 0.0,
        finish: [Finish::Smooth; 6],
        surfaces: Vec::new(),
        model: None,
    })
}

/// The camera `Workspace.CurrentCamera` names, if there is one.
pub fn camera(model: &DataModel) -> Option<Camera> {
    let id = current_camera(model)?;
    Some(Camera {
        transform: transform(model, id)?,
        field_of_view: model
            .read(id)
            .number("FieldOfView", Camera::default().field_of_view),
        ..Camera::default()
    })
}

fn block(
    model: &DataModel,
    id: InstanceId,
    variants: &Variants,
    worn: &worn::Worn,
) -> Option<Block> {
    let is = |class: &str| model.is_a(id, class).unwrap_or(false);
    if !is("BasePart") || is("Terrain") {
        return None;
    }
    let whole = model.read(id).vector("Size")?;
    let material = material(model, id);
    let mut transform = transform(model, id)?;
    let part = PartShape::of(model, id);
    let mut size = part.extent(whole);
    let mut shape = shape_of(part);
    let mut bevel = 0.0;
    let mut custom = None;
    // A mesh in the part draws it another way, moved and made larger as it says.
    let mut scale = [1.0; 3];
    let mut offset = [0.0; 3];
    let mesh = data_mesh(model, id);
    if let (Some(mesh), false) = (mesh, is("MeshPart")) {
        scale = model.read(mesh).vector("Scale").unwrap_or(scale);
        offset = model.read(mesh).vector("Offset").unwrap_or(offset);
    }
    let kind = mesh.and_then(|mesh| mesh_type(model, mesh));
    let kind = kind.as_deref().unwrap_or_default();
    let file = mesh.filter(|_| kind == "FileMesh");
    // A union shows the colours of the parts it is made of, unless told to show its own.
    let mut own_color = true;
    if is("MeshPart") {
        custom = models::of_mesh_part(model, id);
        let content = model.read(id).content("MeshContent");
        let edited = content.as_deref().and_then(placewright_core::made::edited);
        if let (Some(edited), Some(custom)) = (edited, &mut custom) {
            // It keeps the scale and the place it had when the part was made of it.
            custom.fit = placewright_render::Fit::Times;
            size = [0, 1, 2].map(|axis| match edited.size[axis] {
                was if was > 0.0 => size[axis] / was,
                _ => 1.0,
            });
            offset = [0, 1, 2].map(|axis| -edited.middle[axis] * size[axis]);
        }
        let look = custom.is_some().then(|| worn.look(model, id)).flatten();
        if let (Some(look), Some(custom)) = (look, &mut custom) {
            // It is made in the part's own space, as large as it is to be.
            custom.fit = placewright_render::Fit::Times;
            custom.mesh = look.mesh;
            custom.pose.extend(look.limbs);
            (size, offset) = ([1.0; 3], [0.0; 3]);
        }
    } else if let Some((mesh, one_color)) = models::of_union(model, id) {
        (custom, own_color) = (Some(mesh), one_color);
    } else if let Some(file) = file.and_then(|mesh| models::of_file_mesh(model, mesh)) {
        custom = Some(file);
        size = [1.0; 3];
    } else if let Some(body) = clothing::body_mesh(model, id) {
        custom = Some(body);
        (size, scale, offset) = ([1.0; 3], [1.0; 3], [0.0; 3]);
    } else if is("TrussPart") {
        let style = model.read(id).item("Style", 0);
        custom = Some(models::of_made(made::of_truss(whole, style)));
        (scale, offset) = ([1.0; 3], [0.0; 3]);
    } else if mesh.is_some() {
        // A mesh fills the part's whole box, whatever the part's own shape.
        let upright = kind == UPRIGHT;
        shape = match kind {
            "Head" => Shape::Head,
            "Torso" => Shape::Bevelled,
            "Sphere" => Shape::Ball,
            "Cylinder" | UPRIGHT => Shape::Cylinder,
            "Wedge" => Shape::Wedge,
            "CornerWedge" => Shape::CornerWedge,
            "Brick" => Shape::Block,
            _ => shape,
        };
        custom = made::of_ramp(kind).map(models::of_made);
        size = whole;
        if upright {
            // As wide as its narrower side, and stood on its end.
            let wide = whole[0].min(whole[2]);
            (size, scale) = ([whole[1], wide, wide], [scale[1], scale[0], scale[2]]);
            transform.position = transform.point_to_world(offset);
            offset = [0.0; 3];
            transform.rotation = transform.rotation.map(|[x, y, z]| [y, -x, z]);
        }
    }
    size = [size[0] * scale[0], size[1] * scale[1], size[2] * scale[2]];
    // What solid modelling made may lie off the middle of its part.
    let middle = placewright_core::made::middle_of(model.read(id));
    offset = [0, 1, 2].map(|axis| offset[axis] + middle[axis]);
    if offset != [0.0; 3] {
        transform.position = transform.point_to_world(offset);
    }
    if shape == Shape::Bevelled {
        let shortest = size.iter().fold(f32::INFINITY, |a, b| a.min(b.abs()));
        bevel = BEVEL.min(shortest * BEVEL_SHARE);
    }
    let mut surfaces = if custom.is_none() {
        clothing::surfaces(model, id, size)
    } else {
        Vec::new()
    };
    // A truss shows no images.
    if !is("TrussPart") {
        let decals = model.children(id).unwrap_or_default().into_iter();
        let decals = decals.filter(|decal| worn.laid(*decal).is_none());
        surfaces.extend(decals.filter_map(|child| look::surface(model, child)));
    }
    // What only a mesh shows makes a mesh of a part's own shape.
    let variant = variants.of(model, id);
    let rich = |surface: &Surface| surface.maps.is_some() || surface.pixelated;
    if custom.is_none() && (variant.is_some() || surfaces.iter().any(rich)) {
        custom = Some(models::of_made(made::of_shape(shape)));
    }
    if let (Some(custom), Some(variant)) = (&mut custom, variant) {
        // An image of the mesh's own stays over its material.
        custom.skin.get_or_insert(variant);
    }
    Some(Block {
        transform,
        size,
        shape,
        bevel,
        color: if own_color {
            color(model.read(id), "Color", Color::WHITE)
        } else {
            Color::WHITE
        },
        transparency: transparency(model, id),
        cast_shadow: model.read(id).flag("CastShadow", true),
        faded_here: own_transparency(model, id) <= 0.0 && transparency(model, id) > 0.0,
        material,
        reflectance: model.read(id).number("Reflectance", 0.0),
        finish: if matches!(shape, Shape::Ball | Shape::Cylinder) {
            [Finish::Smooth; 6]
        } else {
            look::finish(model, id, material)
        },
        surfaces,
        model: custom,
    })
}

/// The radius the edges of a bevelled part are rounded with, in studs, and the most
/// that may be as a share of the part's shortest side.
pub const BEVEL: f32 = 0.08;
const BEVEL_SHARE: f32 = 0.2;

/// The part's first child that draws it as a mesh.
fn data_mesh(model: &DataModel, id: InstanceId) -> Option<InstanceId> {
    let children = model.children(id).ok()?.into_iter();
    let mut meshes = children.filter(|child| model.is_a(*child, "DataModelMesh") == Ok(true));
    meshes.next()
}

/// What stands for the `MeshType` of a `CylinderMesh`, whose axis is the part's Y.
const UPRIGHT: &str = "Upright";

/// The name of a mesh's `MeshType`, or of what its class has it be.
fn mesh_type(model: &DataModel, mesh: InstanceId) -> Option<Rc<str>> {
    let of = model.read(mesh);
    if of.is("SpecialMesh") {
        return of.item_name("MeshType");
    }
    let kinds = [
        ("BlockMesh", "Brick"),
        ("CylinderMesh", UPRIGHT),
        ("FileMesh", "FileMesh"),
    ];
    let kind = kinds.into_iter().find(|(class, _)| of.is(class))?;
    Some(kind.1.into())
}

/// What a part is made of: the item of the `Material` enum its `Material` names. A
/// part with no `Material`, or one the renderer has no look for, is plastic.
fn material(model: &DataModel, id: InstanceId) -> Material {
    let name = model.read(id).item_name("Material");
    name.and_then(|name| Material::named(&name))
        .unwrap_or_default()
}

/// How see-through a part or a decal is drawn: its `Transparency`, and over that its
/// `LocalTransparencyModifier`, which hides it on this client alone. The modifier
/// takes its share of what the transparency lets through.
fn transparency(model: &DataModel, id: InstanceId) -> f32 {
    let of = model.read(id);
    let own = own_transparency(model, id);
    let local = of.number_or_infinite("LocalTransparencyModifier", 0.0);
    if local <= 0.0 {
        return own;
    }
    1.0 - (1.0 - own.clamp(0.0, 1.0)) * (1.0 - local.clamp(0.0, 1.0))
}

/// How see-through a part or a decal is to everyone.
fn own_transparency(model: &DataModel, id: InstanceId) -> f32 {
    model.read(id).number_or_infinite("Transparency", 0.0)
}

/// Where an instance's `CFrame` puts it.
fn transform(model: &DataModel, id: InstanceId) -> Option<Transform> {
    model.read(id).cframe("CFrame").map(placed)
}

fn placed(at: CFrame) -> Transform {
    Transform {
        position: at.position,
        rotation: at.rotation,
    }
}

fn color(of: Reader<'_>, property: &str, otherwise: Color) -> Color {
    let [r, g, b] = of.color(property, [otherwise.r, otherwise.g, otherwise.b]);
    Color::new(r, g, b)
}
