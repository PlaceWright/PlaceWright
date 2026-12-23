//! Adornments, from the tree to what is drawn.
#![allow(clippy::disallowed_methods)] // A test reads the fonts from disk.

use std::rc::Rc;

use placewright_core::adorn::{WireMark, WireShape, Wires};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::{Adorn, AdornDepth, Camera};
use placewright_scene::Adornments;
use placewright_text::Fonts;

fn model() -> (DataModel, InstanceId) {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let workspace = model.create_service("Workspace").unwrap();
    let part = child(&mut model, "Part", workspace);
    let at = CFrame::from_position([10.0, 0.0, 0.0]);
    model.set(part, "CFrame", Value::CFrame(at)).unwrap();
    let size = Value::Vector3([4.0, 2.0, 6.0]);
    model.set(part, "Size", size).unwrap();
    (model, part)
}

fn child(model: &mut DataModel, class: &str, parent: InstanceId) -> InstanceId {
    let id = model.create(class).unwrap();
    model.set_parent(id, Some(parent)).unwrap();
    id
}

/// An adornment on a part, inside it.
fn adorn(model: &mut DataModel, class: &str, part: InstanceId) -> InstanceId {
    let id = child(model, class, part);
    model
        .set(id, "Adornee", Value::Instance(Some(part)))
        .unwrap();
    id
}

fn read(model: &DataModel) -> Vec<Adorn> {
    let (wires, mut fonts) = (Wires::new(), Fonts::new());
    Adornments::default().read(model, &wires, &mut fonts, &Camera::default())
}

/// The least and the greatest of its corners.
fn bounds(adorn: &Adorn) -> [[f32; 3]; 2] {
    let of = |pick: fn(f32, f32) -> f32| {
        let corners = adorn.corners.iter().map(|corner| corner.at);
        corners
            .reduce(|a, b| [0, 1, 2].map(|n| pick(a[n], b[n])))
            .unwrap()
    };
    [of(f32::min), of(f32::max)]
}

#[track_caller]
fn near(found: [[f32; 3]; 2], wanted: [[f32; 3]; 2]) {
    let pairs = found.iter().flatten().zip(wanted.iter().flatten());
    assert!(
        pairs.into_iter().all(|(a, b)| (a - b).abs() < 1e-3),
        "{found:?} for {wanted:?}"
    );
}

#[test]
fn a_selection_box_has_edges_and_shows_its_faces_when_asked() {
    let (mut model, part) = model();
    let id = adorn(&mut model, "SelectionBox", part);
    model.set(id, "LineThickness", Value::Number(0.5)).unwrap();
    let found = read(&model);
    assert_eq!(found.len(), 1);
    near(
        bounds(&found[0]),
        [[7.75, -1.25, -3.25], [12.25, 1.25, 3.25]],
    );
    let clear = Value::Number(0.5);
    model.set(id, "SurfaceTransparency", clear).unwrap();
    assert_eq!(read(&model).len(), 2);
    model.set(id, "Visible", Value::Bool(false)).unwrap();
    assert!(read(&model).is_empty());
}

#[test]
fn an_adornment_shows_only_in_the_world_or_the_interface_and_on_something_there() {
    let (mut model, part) = model();
    let id = adorn(&mut model, "SphereHandleAdornment", part);
    assert_eq!(read(&model).len(), 1);
    model.set(id, "Adornee", Value::Instance(None)).unwrap();
    assert!(read(&model).is_empty());
    let whole = model.parent(part).unwrap().unwrap();
    let group = child(&mut model, "Model", whole);
    model
        .set(id, "Adornee", Value::Instance(Some(group)))
        .unwrap();
    assert!(read(&model).is_empty(), "a model with no part");
    model.set_parent(part, Some(group)).unwrap();
    assert_eq!(read(&model).len(), 1);
    model.set_parent(id, None).unwrap();
    assert!(read(&model).is_empty());
    let holder = model.create_unchecked("PlayerGui").unwrap();
    model.set_parent(id, Some(holder)).unwrap();
    assert_eq!(read(&model).len(), 1);
}

#[test]
fn a_handle_is_put_by_its_share_of_the_size_and_then_by_its_cframe() {
    let (mut model, part) = model();
    let id = adorn(&mut model, "BoxHandleAdornment", part);
    let shift = Value::Vector3([0.0, 1.0, 0.0]);
    model.set(id, "SizeRelativeOffset", shift).unwrap();
    let own = CFrame::from_position([0.0, 0.0, 5.0]);
    model.set(id, "CFrame", Value::CFrame(own)).unwrap();
    near(
        bounds(&read(&model)[0]),
        [[9.5, 0.5, 4.5], [10.5, 1.5, 5.5]],
    );
}

#[test]
fn how_a_handle_is_hidden_follows_its_shading_and_then_always_on_top() {
    let (mut model, part) = model();
    let id = adorn(&mut model, "ConeHandleAdornment", part);
    let mut look = |shading: u32, on_top: bool, order: i64| {
        let shading = Value::enum_item("AdornShading", shading);
        model.set(id, "Shading", shading).unwrap();
        model.set(id, "AlwaysOnTop", Value::Bool(on_top)).unwrap();
        model.set(id, "ZIndex", Value::Int(order)).unwrap();
        let found = read(&model);
        (found[0].depth, found[0].lit)
    };
    assert_eq!(look(0, false, 3), (AdornDepth::Hidden, false));
    assert_eq!(look(0, true, 3), (AdornDepth::OnTop(3), false));
    assert_eq!(look(0, true, -1), (AdornDepth::Hidden, false));
    assert_eq!(look(1, true, 3), (AdornDepth::Hidden, true));
    assert_eq!(look(2, false, 3), (AdornDepth::Through, false));
    assert_eq!(look(3, false, 3), (AdornDepth::Through, true));
    assert_eq!(look(4, false, 3), (AdornDepth::OnTop(3), false));
}

#[test]
fn handles_stand_off_the_faces_they_are_asked_for() {
    let (mut model, part) = model();
    let id = adorn(&mut model, "Handles", part);
    assert_eq!(read(&model).len(), 6);
    let faces = rbx_types::Variant::Faces(rbx_types::Faces::TOP);
    let faces = placewright_classdata::opaque(&faces);
    model.set(id, "Faces", faces).unwrap();
    let found = read(&model);
    assert_eq!(found.len(), 1);
    assert!(bounds(&found[0])[0][1] > 1.0);
    adorn(&mut model, "ArcHandles", part);
    assert_eq!(read(&model).len(), 4);
}

#[test]
fn every_handle_adornment_draws_something() {
    let (mut model, part) = model();
    for class in [
        "SelectionSphere",
        "SurfaceSelection",
        "CylinderHandleAdornment",
        "PyramidHandleAdornment",
        "LineHandleAdornment",
        "ImageHandleAdornment",
    ] {
        let id = adorn(&mut model, class, part);
        let found = read(&model);
        assert_eq!(found.len(), 1, "{class}");
        assert_eq!(found[0].image.is_some(), class == "ImageHandleAdornment");
        model.destroy(id).unwrap();
    }
}

#[test]
fn a_wireframe_shows_its_marks_as_they_were_added() {
    let (mut model, part) = model();
    let id = adorn(&mut model, "WireframeHandleAdornment", part);
    model
        .set(id, "Scale", Value::Vector3([1.0, 2.0, 1.0]))
        .unwrap();
    let mark = |shape, red| WireMark {
        shape,
        color: [red, 0.0, 0.0],
        transparency: 0.0,
        thickness: 2.0,
    };
    let line = WireShape::Line {
        from: [0.0; 3],
        to: [0.0, 3.0, 0.0],
    };
    let text = WireShape::Text {
        at: [0.0; 3],
        text: "ab b".into(),
        size: 20.0,
    };
    let wires = Wires::from([(id, vec![mark(line, 1.0), mark(text, 0.5)])]);
    let mut adornments = Adornments::default();
    let mut fonts = Fonts::new();
    let mut read = |fonts: &mut Fonts| adornments.read(&model, &wires, fonts, &Camera::default());
    assert_eq!(read(&mut fonts).len(), 1, "the font has not come");
    for id in fonts.take_wanted() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/");
        let name = id.rsplit('/').next().unwrap();
        let bytes = std::fs::read(format!("{folder}{name}")).unwrap();
        fonts.supply(&id, Rc::from(bytes)).unwrap();
    }
    let found = read(&mut fonts);
    // Three letters and a space, then the line.
    assert_eq!(found.len(), 4);
    assert_eq!(found[1].image, found[2].image, "one letter, one image");
    assert_ne!(found[0].image, found[1].image);
    assert_eq!(found[0].corners[0].color.r, 0.5);
    assert_eq!(found[3].corners[0].color.r, 1.0);
    near(bounds(&found[3]), [[10.0, 0.0, 0.0], [10.0, 6.0, 0.0]]);
}
