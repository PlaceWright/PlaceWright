//! A part a `Motor6D` holds to another moves as one body with it.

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
fn a_part_a_motor_holds_moves_as_one_body_with_the_first() {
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
    let above = Value::CFrame(CFrame::from_position([0.0, 3.0, 0.0]));
    model.set(joint, "C0", above).unwrap();
    model.set_parent(joint, Some(held)).unwrap();

    let mut physics = Physics::new();
    for _ in 0..30 {
        physics.step(&mut model, 1.0 / 60.0);
    }
    let height = |model: &DataModel, id| match model.get(id, "CFrame").unwrap() {
        Value::CFrame(cframe) => cframe.position[1],
        other => panic!("{other:?}"),
    };
    let fallen = height(&model, root);
    assert!(fallen < 99.0, "the first falls");
    assert!(
        (height(&model, held) - fallen - 3.0).abs() < 1e-3,
        "and carries the held one"
    );

    // A joint that is switched off holds nothing: a push on one leaves the other.
    model.set(joint, "Enabled", Value::Bool(false)).unwrap();
    let up = Value::Vector3([0.0, 60.0, 0.0]);
    model.set(held, "AssemblyLinearVelocity", up).unwrap();
    for _ in 0..30 {
        physics.step(&mut model, 1.0 / 60.0);
    }
    assert!(height(&model, held) > height(&model, root) + 20.0);
}
