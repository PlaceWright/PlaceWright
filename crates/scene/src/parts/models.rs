//! Reads what draws a part as a custom mesh: a `MeshPart`, or a `SpecialMesh` that
//! names a file, with the images over it and the bones that bend it.

use std::rc::Rc;

use placewright_core::{made, union, DataModel, InstanceId, Reader};
use placewright_mesh::FACE_CONTROLS;
use placewright_render::{
    AlphaMode, Color, Fidelity, Fit, Lay, Maps, Model, Shade, Skin, Transform,
};

use crate::parts::look;
use crate::{color, placed, transform};

/// The custom mesh a `MeshPart` names, if it names one. A `SurfaceAppearance` in the
/// part says what is over it, else the part's own image does. With `Bone`s in the part,
/// the mesh is bent to where they are.
pub(crate) fn of_mesh_part(model: &DataModel, id: InstanceId) -> Option<Box<Model>> {
    let mesh = file(&model.read(id).content("MeshContent")?);
    let mut pose = Vec::new();
    bones(model, id, &Transform::IDENTITY, &mut pose, 0);
    let appearance = model
        .find_first_child_of_class(id, "SurfaceAppearance")
        .ok()
        .flatten();
    // Studio gives no heed to the colours of the vertices under one.
    let shade = match appearance {
        Some(_) => Shade::None,
        None => Shade::default(),
    };
    let skin = match appearance {
        Some(appearance) => Some(surface_appearance(model, appearance)),
        None => model
            .read(id)
            .content("TextureContent")
            .map(|image| painted(image, Color::WHITE)),
    };
    Some(Box::new(Model {
        mesh,
        fit: Fit::Fill,
        pose,
        face: face(model, id),
        double_sided: model.read(id).flag("DoubleSided", false),
        skin,
        shade,
        fidelity: fidelity(model.read(id)),
    }))
}

/// How far the `FaceControls` in a head has each control that is not at rest.
fn face(model: &DataModel, head: InstanceId) -> Vec<(u8, f32)> {
    let found = model.find_first_child_of_class(head, "FaceControls");
    let Some(controls) = found.ok().flatten().map(|id| model.read(id)) else {
        return Vec::new();
    };
    let shares = (0u8..).zip(FACE_CONTROLS).filter_map(|(control, name)| {
        let share = controls.number(name, 0.0).clamp(0.0, 1.0);
        (share > 0.0).then_some((control, share))
    });
    shares.collect()
}

/// The file a part's mesh is. Where in the part it lies is for the block to say. One
/// that a script edits is shown as it is now.
pub(crate) fn file(mesh: &Rc<str>) -> Rc<str> {
    if let Some(edited) = made::edited(mesh) {
        return edited.live.into();
    }
    match made::split(mesh).0 {
        whole if whole.len() == mesh.len() => Rc::clone(mesh),
        file => file.into(),
    }
}

/// The mesh a union was made into as its place was loaded, if it was, with whether it
/// shows its own `Color` and not those of the parts it is made of.
pub(crate) fn of_union(model: &DataModel, id: InstanceId) -> Option<(Box<Model>, bool)> {
    let of = model.read(id);
    let mesh = of.content(union::MESH)?;
    let one_color = of.flag("UsePartColor", false);
    let custom = Model {
        mesh: smoothed(&file(&mesh), of.number("SmoothingAngle", 0.0)),
        fit: Fit::Fill,
        pose: Vec::new(),
        face: Vec::new(),
        double_sided: false,
        shade: if one_color { Shade::None } else { Shade::Paint },
        fidelity: fidelity(of),
        skin: None,
    };
    Some((Box::new(custom), one_color))
}

/// What a part's `RenderFidelity` asks for.
fn fidelity(part: Reader<'_>) -> Fidelity {
    match part.item("RenderFidelity", 0) {
        1 => Fidelity::Precise,
        2 => Fidelity::Performance,
        _ => Fidelity::Automatic,
    }
}

/// Between the name of a mesh and the angle its faces are smoothed within, in degrees.
const SMOOTH: &str = "#smooth=";

/// The name of a mesh with its faces smoothed where they meet within an angle: a
/// picture names it, and the [feed](crate::images::ImageFeed) makes it of the mesh.
fn smoothed(mesh: &Rc<str>, degrees: f32) -> Rc<str> {
    let degrees = degrees.clamp(0.0, 180.0).round() as u8;
    if degrees == 0 {
        return mesh.clone();
    }
    smoothed_name(mesh, degrees).into()
}

/// The mesh a [smoothed] name is made of, and the angle.
pub(crate) fn of_smoothed(name: &str) -> Option<(&str, u8)> {
    let (mesh, degrees) = name.rsplit_once(SMOOTH)?;
    Some((mesh, degrees.parse().ok()?))
}

/// The name of a mesh smoothed within an angle.
pub(crate) fn smoothed_name(mesh: &str, degrees: u8) -> String {
    format!("{mesh}{SMOOTH}{degrees}")
}

/// The custom mesh a `FileMesh`, or a `SpecialMesh` whose `MeshType` is that, names, if
/// it names one. It is drawn at its own size times the `Scale`, whatever the part's size.
pub(crate) fn of_file_mesh(model: &DataModel, mesh: InstanceId) -> Option<Box<Model>> {
    let [r, g, b] = model.read(mesh).vector("VertexColor").unwrap_or([1.0; 3]);
    let tint = Color::new(r, g, b);
    Some(Box::new(Model {
        mesh: model.read(mesh).content("MeshContent")?,
        fit: Fit::Times,
        pose: Vec::new(),
        face: Vec::new(),
        double_sided: false,
        shade: Shade::default(),
        fidelity: Fidelity::default(),
        skin: model
            .read(mesh)
            .content("TextureContent")
            .map(|image| painted(image, tint)),
    }))
}

/// One image over the part's own colour, on a face that shines as its material does.
pub(crate) fn painted(image: Rc<str>, tint: Color) -> Skin {
    Skin {
        color: Some(image),
        maps: Maps::default(),
        alpha: AlphaMode::Overlay,
        tint,
        shines_as_material: true,
        lay: Lay::Own,
        pixelated: false,
    }
}

/// A mesh [made here](crate::parts::made), as large as its part.
pub(crate) fn of_made(mesh: Rc<str>) -> Box<Model> {
    Box::new(Model {
        mesh,
        fit: Fit::Fill,
        pose: Vec::new(),
        face: Vec::new(),
        double_sided: false,
        shade: Shade::default(),
        fidelity: Fidelity::default(),
        skin: None,
    })
}

fn surface_appearance(model: &DataModel, id: InstanceId) -> Skin {
    Skin {
        color: model.read(id).content("ColorMapContent"),
        maps: look::maps(model.read(id)),
        alpha: match model.read(id).item_name("AlphaMode").as_deref() {
            Some("Transparency") => AlphaMode::Transparency,
            Some("TintMask") => AlphaMode::TintMask,
            Some("Opaque") => AlphaMode::Opaque,
            _ => AlphaMode::Overlay,
        },
        tint: color(model.read(id), "Color", Color::WHITE),
        shines_as_material: false,
        lay: Lay::Own,
        pixelated: look::pixelated(model.read(id)),
    }
}

/// How many bones deep a skeleton is followed.
const DEEPEST: usize = 128;

/// Adds the bones in `parent`, which is at `at` in the part's space, and those in them:
/// each is where its `CFrame` puts it on what holds it, moved by its `Transform`.
pub(crate) fn bones(
    model: &DataModel,
    parent: InstanceId,
    at: &Transform,
    out: &mut Vec<(Rc<str>, Transform)>,
    deep: usize,
) {
    if deep >= DEEPEST {
        return;
    }
    for child in model.children(parent).unwrap_or_default() {
        if !model.is_a(child, "Bone").unwrap_or(false) {
            continue;
        }
        let mut here = *at;
        if let Some(own) = transform(model, child) {
            here = within(&here, &own);
        }
        if let Some(moved) = model.read(child).cframe("Transform") {
            here = within(&here, &placed(moved));
        }
        if let Ok(name) = model.name(child) {
            out.push((name, here));
        }
        bones(model, child, &here, out, deep + 1);
    }
}

/// `inner`, given in `outer`'s space, in the space `outer` is given in.
pub(crate) fn within(outer: &Transform, inner: &Transform) -> Transform {
    let columns = [0, 1, 2].map(|axis| outer.direction_to_world(inner.axis(axis)));
    Transform {
        position: outer.point_to_world(inner.position),
        rotation: [0, 1, 2].map(|row| [0, 1, 2].map(|column| columns[column][row])),
    }
}
