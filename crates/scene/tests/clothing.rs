//! Shirts, trousers and body meshes on the limbs of characters.

use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::{Block, Face, Tiling};
use placewright_scene::blocks;

/// A character with parts of these names and sizes, side by side, and its model.
fn character(parts: &[(&str, [f32; 3])]) -> (DataModel, InstanceId) {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let workspace = model.create_service("Workspace").unwrap();
    let body = child(&mut model, "Model", workspace);
    child(&mut model, "Humanoid", body);
    for (name, size) in parts {
        let part = child(&mut model, "Part", body);
        model.set(part, "Name", Value::string(*name)).unwrap();
        model.set(part, "Size", Value::Vector3(*size)).unwrap();
    }
    (model, body)
}

fn child(model: &mut DataModel, class: &str, parent: InstanceId) -> InstanceId {
    let id = model.create(class).unwrap();
    model.set_parent(id, Some(parent)).unwrap();
    id
}

fn wear(model: &mut DataModel, body: InstanceId, class: &str, property: &str, image: &str) {
    let worn = child(model, class, body);
    let value = Value::Content(Some(image.into()));
    model.set(worn, property, value).unwrap();
}

/// The images on one face of a block, each with the corners of the share of it that
/// shows: left, top, right, bottom.
fn shown(block: &Block, face: Face) -> Vec<(String, [f32; 4])> {
    let on = block.surfaces.iter().filter(|s| s.face == face);
    on.map(|surface| {
        let Tiling::Repeat {
            studs_per_tile: tile,
            offset_studs: offset,
        } = surface.tiling
        else {
            panic!("a piece of clothing is stretched");
        };
        let [across, down] = match face {
            Face::Right | Face::Left => [block.size[2], block.size[1]],
            Face::Top | Face::Bottom => [block.size[0], block.size[2]],
            _ => [block.size[0], block.size[1]],
        };
        let [left, top] = [offset[0] / tile[0], offset[1] / tile[1]];
        let corners = [left, top, left + across / tile[0], top + down / tile[1]];
        (surface.image.to_string(), corners)
    })
    .collect()
}

fn close(a: [f32; 4], pixels: [f32; 4]) -> bool {
    let of = [585.0, 559.0, 585.0, 559.0];
    (0..4).all(|n| (a[n] * of[n] - pixels[n]).abs() < 0.05)
}

#[test]
fn a_shirt_covers_the_torso_and_the_arms_with_its_pieces() {
    let (mut model, body) = character(&[
        ("Torso", [2.0, 2.0, 1.0]),
        ("Left Arm", [1.0, 2.0, 1.0]),
        ("Left Leg", [1.0, 2.0, 1.0]),
    ]);
    wear(&mut model, body, "Shirt", "ShirtTemplateContent", "shirt");
    wear(&mut model, body, "Pants", "PantsTemplateContent", "pants");
    let blocks = blocks(&model);
    let front = shown(&blocks[0], Face::Front);
    let names: Vec<_> = front.iter().map(|(image, _)| image.as_str()).collect();
    assert_eq!(
        names,
        ["pants", "shirt"],
        "the shirt is worn over the trousers"
    );
    assert!(close(front[1].1, [231.0, 74.0, 359.0, 202.0]), "{front:?}");
    let arm = shown(&blocks[1], Face::Back);
    assert_eq!(arm.len(), 1);
    assert!(close(arm[0].1, [440.0, 355.0, 504.0, 483.0]), "{arm:?}");
    assert_eq!(shown(&blocks[2], Face::Left)[0].0, "pants");
}

#[test]
fn the_parts_of_a_limb_share_the_height_of_its_piece() {
    let (mut model, body) = character(&[
        ("RightUpperArm", [1.0, 1.0, 1.0]),
        ("RightLowerArm", [1.0, 2.0, 1.0]),
        ("RightHand", [1.0, 1.0, 1.0]),
    ]);
    wear(&mut model, body, "Shirt", "ShirtTemplateContent", "shirt");
    let blocks = blocks(&model);
    let front = |n: usize| shown(&blocks[n], Face::Front)[0].1;
    assert!(close(front(0), [217.0, 355.0, 281.0, 387.0]));
    assert!(close(front(1), [217.0, 387.0, 281.0, 451.0]));
    assert!(close(front(2), [217.0, 451.0, 281.0, 483.0]));
    let ends = |n: usize| [Face::Top, Face::Bottom].map(|face| shown(&blocks[n], face).len());
    assert_eq!([ends(0), ends(1), ends(2)], [[1; 2]; 3]);
    // Where two meet, each ends in the row of the front they meet at.
    let end = |n: usize, face| shown(&blocks[n], face)[0].1;
    assert!(close(end(0, Face::Top), [217.0, 289.0, 281.0, 353.0]));
    assert!(close(end(0, Face::Bottom), [217.0, 386.0, 281.0, 387.0]));
    assert!(close(end(1, Face::Top), [217.0, 387.0, 281.0, 388.0]));
    assert!(close(end(2, Face::Bottom), [217.0, 485.0, 281.0, 549.0]));
}

#[test]
fn only_a_character_wears_clothes_and_a_mesh_takes_a_limbs_place() {
    let (mut model, body) = character(&[("Left Leg", [1.0, 2.0, 1.0])]);
    let mesh = child(&mut model, "CharacterMesh", body);
    let leg = model.class_db().enum_item("BodyPart", "LeftLeg").unwrap();
    let leg = Value::enum_item("BodyPart", leg.value);
    model.set(mesh, "BodyPart", leg).unwrap();
    model.set(mesh, "MeshId", Value::Int(7)).unwrap();
    model.set(mesh, "OverlayTextureId", Value::Int(8)).unwrap();
    let drawn = blocks(&model).remove(0).model.unwrap();
    assert_eq!(&*drawn.mesh, "rbxassetid://7");
    let skin = drawn.skin.unwrap();
    assert_eq!(skin.color.as_deref(), Some("rbxassetid://8"));

    model.destroy(mesh).unwrap();
    wear(&mut model, body, "Pants", "PantsTemplateContent", "pants");
    assert!(!blocks(&model)[0].surfaces.is_empty());
    let humanoid = model.find_first_child(body, "Humanoid").unwrap().unwrap();
    model.destroy(humanoid).unwrap();
    assert!(blocks(&model)[0].surfaces.is_empty());
}

#[test]
fn clothes_are_hidden_with_the_limb_they_are_on() {
    let (mut model, body) = character(&[("Torso", [2.0, 2.0, 1.0])]);
    wear(&mut model, body, "Shirt", "ShirtTemplateContent", "shirt");
    let torso = model.find_first_child(body, "Torso").unwrap().unwrap();
    for (own, here, seen) in [
        (0.0, 0.0, 0.0),
        (0.0, 0.5, 0.5),
        (0.5, 0.5, 0.75),
        (0.0, 1.0, 1.0),
    ] {
        for (name, value) in [("Transparency", own), ("LocalTransparencyModifier", here)] {
            model.set(torso, name, Value::Number(value)).unwrap();
        }
        let torso = &blocks(&model)[0];
        assert_eq!(torso.transparency, seen);
        assert!(!torso.surfaces.is_empty());
        assert!(torso.surfaces.iter().all(|worn| worn.transparency == seen));
        // Hidden for this player alone, it casts the shadow it would.
        assert_eq!(torso.faded_here, own == 0.0 && here > 0.0);
    }
}
