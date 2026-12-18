//! A part a `Motor6D` holds to another is no body of its own.

use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::Physics;

fn part(model: &mut DataModel, parent: InstanceId, height: f32) -> InstanceId {
    let part = model.create("Part").unwrap();
    let at = Value::CFrame(CFrame::from_position([0.0, height, 0.0]));
    model.set(part, "CFrame", at).unwrap();
    model.set_parent(part, Some(parent)).unwrap();
    part
}

#[test]
fn only_the_part_a_joint_hangs_from_is_simulated() {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let workspace = model.create_service("Workspace").unwrap();
    let root = part(&mut model, workspace, 100.0);
    let held = part(&mut model, workspace, 103.0);
    let joint = model.create("Motor6D").unwrap();
    model
        .set(joint, "Part0", Value::Instance(Some(root)))
        .unwrap();
    model
        .set(joint, "Part1", Value::Instance(Some(held)))
        .unwrap();
    model.set_parent(joint, Some(held)).unwrap();

    let mut physics = Physics::new();
    for _ in 0..30 {
        physics.step(&mut model, 1.0 / 60.0);
    }
    assert!(physics.tracks(root) && !physics.tracks(held));
    let height = |model: &DataModel, id| match model.get(id, "CFrame").unwrap() {
        Value::CFrame(cframe) => cframe.position[1],
        other => panic!("{other:?}"),
    };
    assert!(height(&model, root) < 99.0, "the root falls");
    assert_eq!(
        height(&model, held),
        103.0,
        "the held part is left to its joint"
    );

    // A joint that is switched off holds nothing: the part is a body again.
    model.set(joint, "Enabled", Value::Bool(false)).unwrap();
    physics.step(&mut model, 1.0 / 60.0);
    assert!(physics.tracks(held));
    assert!(height(&model, held) < 103.0);
}
