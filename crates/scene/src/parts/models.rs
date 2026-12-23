//! Reads what draws a part as a custom mesh: a `MeshPart`, or a `SpecialMesh` that
//! names a file, with the images over it and the bones that bend it.

use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::{AlphaMode, Color, Fit, Model, Skin, Transform};

use crate::{color, transform};

/// The custom mesh a `MeshPart` names, if it names one. A `SurfaceAppearance` in the
/// part says what is over it, else the part's own image does. With `Bone`s in the part,
/// the mesh is bent to where they are.
pub(crate) fn of_mesh_part(model: &DataModel, id: InstanceId) -> Option<Box<Model>> {
    let mesh = content(model, id, "MeshContent")?;
    let mut pose = Vec::new();
    bones(model, id, &Transform::IDENTITY, &mut pose, 0);
    let appearance = model
        .find_first_child_of_class(id, "SurfaceAppearance")
        .ok()
        .flatten();
    let skin = match appearance {
        Some(appearance) => Some(surface_appearance(model, appearance)),
        None => content(model, id, "TextureContent").map(|image| painted(image, Color::WHITE)),
    };
    Some(Box::new(Model {
        mesh,
        fit: Fit::Fill,
        pose,
        double_sided: model.get(id, "DoubleSided") == Ok(Value::Bool(true)),
        skin,
    }))
}

/// The custom mesh a `SpecialMesh` whose `MeshType` is `FileMesh` names, if it names
/// one. It is drawn at its own size times the `Scale`, whatever the part's size.
pub(crate) fn of_file_mesh(model: &DataModel, mesh: InstanceId) -> Option<Box<Model>> {
    let tint = match model.get(mesh, "VertexColor") {
        Ok(Value::Vector3([r, g, b])) => Color::new(r, g, b),
        _ => Color::WHITE,
    };
    Some(Box::new(Model {
        mesh: content(model, mesh, "MeshContent")?,
        fit: Fit::Times,
        pose: Vec::new(),
        double_sided: false,
        skin: content(model, mesh, "TextureContent").map(|image| painted(image, tint)),
    }))
}

/// One image over the part's own colour, on a face that shines as its material does.
fn painted(image: Rc<str>, tint: Color) -> Skin {
    Skin {
        color: Some(image),
        normal: None,
        roughness: None,
        metalness: None,
        alpha: AlphaMode::Overlay,
        tint,
        shines_as_material: true,
    }
}

fn surface_appearance(model: &DataModel, id: InstanceId) -> Skin {
    let alpha = match model.get(id, "AlphaMode") {
        Ok(Value::Enum(item)) => model.class_db().enum_item("AlphaMode", item.value),
        _ => None,
    };
    Skin {
        color: content(model, id, "ColorMapContent"),
        normal: content(model, id, "NormalMapContent"),
        roughness: content(model, id, "RoughnessMapContent"),
        metalness: content(model, id, "MetalnessMapContent"),
        alpha: match alpha.as_ref().map(|item| &*item.name) {
            Some("Transparency") => AlphaMode::Transparency,
            Some("TintMask") => AlphaMode::TintMask,
            Some("Opaque") => AlphaMode::Opaque,
            _ => AlphaMode::Overlay,
        },
        tint: color(model, id, "Color").unwrap_or(Color::WHITE),
        shines_as_material: false,
    }
}

/// The asset a content property names, if any.
fn content(model: &DataModel, id: InstanceId, property: &str) -> Option<Rc<str>> {
    match model.get(id, property).ok()? {
        Value::Content(Some(name)) if !name.is_empty() => Some(name),
        _ => None,
    }
}

/// How many bones deep a skeleton is followed.
const DEEPEST: usize = 128;

/// Adds the bones in `parent`, which is at `at` in the part's space, and those in them:
/// each is where its `CFrame` puts it on what holds it, moved by its `Transform`.
fn bones(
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
        if let Ok(Value::CFrame(moved)) = model.get(child, "Transform") {
            let moved = Transform {
                position: moved.position,
                rotation: moved.rotation,
            };
            here = within(&here, &moved);
        }
        if let Ok(name) = model.name(child) {
            out.push((name, here));
        }
        bones(model, child, &here, out, deep + 1);
    }
}

/// `inner`, given in `outer`'s space, in the space `outer` is given in.
fn within(outer: &Transform, inner: &Transform) -> Transform {
    let columns = [0, 1, 2].map(|axis| outer.direction_to_world(inner.axis(axis)));
    Transform {
        position: outer.point_to_world(inner.position),
        rotation: [0, 1, 2].map(|row| [0, 1, 2].map(|column| columns[column][row])),
    }
}
