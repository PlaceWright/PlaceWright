//! The shapes and the anchored and loose parts of a saved place of parts: a marble
//! block with a loose rubber ball resting on it, an anchored rock wedge and a loose
//! neon cylinder stood on end.
//!
//! It reads the fixture `fixtures/places/02-parts/Parts.rbxlx`.
#![allow(clippy::disallowed_methods)] // The test reads the place file; the crate does not.

use std::path::PathBuf;
use std::rc::Rc;

use placewright_core::part::PartShape;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::Physics;

fn cframe(model: &DataModel, id: InstanceId) -> placewright_core::value::CFrame {
    match model.get(id, "CFrame").unwrap() {
        Value::CFrame(cframe) => cframe,
        other => panic!("CFrame is {other:?}"),
    }
}

#[test]
fn the_saved_parts_keep_their_shapes_and_their_places() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/places/02-parts/Parts.rbxlx");
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let classes = Rc::new(placewright_classdata::class_db());
    let mut model = placewright_place::load(&bytes, &classes).unwrap();
    let workspace = model.service("Workspace").unwrap();
    let parts: Vec<InstanceId> = model
        .children(workspace)
        .unwrap()
        .into_iter()
        .filter(|id| &*model.class_name(*id).unwrap() == "Part")
        .collect();
    let of = |shape: PartShape| {
        *parts
            .iter()
            .find(|id| PartShape::of(&model, **id) == shape)
            .unwrap_or_else(|| panic!("a {shape:?}"))
    };
    let (ball, wedge, cylinder) = (
        of(PartShape::Ball),
        of(PartShape::Wedge),
        of(PartShape::Cylinder),
    );
    let before: Vec<_> = parts.iter().map(|id| cframe(&model, *id)).collect();

    let mut physics = Physics::new();
    for _ in 0..180 {
        physics.step(&mut model, 1.0 / 60.0);
    }
    for (id, was) in parts.iter().zip(&before) {
        let now = cframe(&model, *id);
        let anchored = model.get(*id, "Anchored") == Ok(Value::Bool(true));
        if anchored {
            assert_eq!(&now, was, "an anchored part stays");
        } else {
            // Saved at rest, a loose part stays at rest where it was.
            let moved = (0..3)
                .map(|axis| (now.position[axis] - was.position[axis]).abs())
                .fold(0.0, f32::max);
            assert!(moved < 0.1, "{id:?} moved {moved}");
        }
    }
    assert!(model.get(wedge, "Anchored") == Ok(Value::Bool(true)));
    // The ball rests on the block and the cylinder stands on end.
    assert!(model.get(ball, "Anchored") != Ok(Value::Bool(true)));
    assert!(cframe(&model, cylinder).right_vector()[1].abs() > 0.99);
}
