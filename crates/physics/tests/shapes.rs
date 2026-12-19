//! Each part shape collides as itself, and anchored parts stay while unanchored ones
//! fall, roll, slide and stack. The sizes and masses are the ones Studio's ray casts
//! and `GetMass` give for the same parts.

use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::{BodyId, Physics, PhysicsWorld};

const DT: f64 = 1.0 / 60.0;

fn baseplate() -> (DataModel, InstanceId) {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let workspace = model.create_service("Workspace").unwrap();
    part(
        &mut model,
        workspace,
        "Part",
        None,
        CFrame::from_position([0.0, -8.0, 0.0]),
        [2048.0, 16.0, 2048.0],
        true,
    );
    (model, workspace)
}

fn part(
    model: &mut DataModel,
    parent: InstanceId,
    class: &str,
    shape: Option<&str>,
    cframe: CFrame,
    size: [f32; 3],
    anchored: bool,
) -> InstanceId {
    let part = model.create(class).unwrap();
    if let Some(shape) = shape {
        let item = model.class_db().enum_item("PartType", shape).unwrap().value;
        model
            .set(part, "Shape", Value::enum_item("PartType", item))
            .unwrap();
    }
    model.set(part, "Size", Value::Vector3(size)).unwrap();
    model.set(part, "CFrame", Value::CFrame(cframe)).unwrap();
    model.set(part, "Anchored", Value::Bool(anchored)).unwrap();
    model.set_parent(part, Some(parent)).unwrap();
    part
}

fn cframe(model: &DataModel, id: InstanceId) -> CFrame {
    match model.get(id, "CFrame").unwrap() {
        Value::CFrame(cframe) => cframe,
        other => panic!("CFrame is {other:?}"),
    }
}

fn vector(model: &DataModel, id: InstanceId, name: &str) -> [f32; 3] {
    match model.get(id, name).unwrap() {
        Value::Vector3(v) => v,
        other => panic!("{name} is {other:?}"),
    }
}

fn length(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn steps(physics: &mut Physics, model: &mut DataModel, count: usize) {
    for _ in 0..count {
        physics.step(model, DT);
    }
}

/// Where a ray straight down from high above `(x, z)` meets the part, if it does.
fn height(physics: &Physics, x: f32, z: f32, part: InstanceId) -> Option<f32> {
    let hit = physics.cast_ray([x, 100.0, z], [0.0, -200.0, 0.0], &|id| id != part)?;
    Some(hit.point[1])
}

#[test]
fn each_shape_is_where_studio_shows_it_and_weighs_what_it_does() {
    let (mut model, workspace) = baseplate();
    let at = |x: f32| CFrame::from_position([x, 50.0, 0.0]);
    let wedge = part(
        &mut model,
        workspace,
        "WedgePart",
        None,
        at(0.0),
        [4.0; 3],
        true,
    );
    let shaped = part(
        &mut model,
        workspace,
        "Part",
        Some("Wedge"),
        at(10.0),
        [4.0; 3],
        true,
    );
    let corner = part(
        &mut model,
        workspace,
        "CornerWedgePart",
        None,
        at(20.0),
        [4.0; 3],
        true,
    );
    let ball = part(
        &mut model,
        workspace,
        "Part",
        Some("Ball"),
        at(30.0),
        [2.0, 4.0, 6.0],
        true,
    );
    let cylinder = part(
        &mut model,
        workspace,
        "Part",
        Some("Cylinder"),
        at(40.0),
        [6.0, 2.0, 4.0],
        true,
    );
    let mut physics = Physics::new();
    physics.sync(&model);
    physics.world_mut().step(1.0 / 240.0);

    // A wedge's top rises from its front (-Z) to its back.
    for (part, x) in [(wedge, 0.0), (shaped, 10.0)] {
        for z in [-1.5f32, 0.0, 1.5] {
            let y = height(&physics, x, z, part).unwrap() - 50.0;
            assert!((y - z).abs() < 0.01, "{z}: {y}");
        }
    }
    // A corner wedge's peak stands over its corner at +X and -Z.
    for (dx, z) in [
        (1.5f32, -1.5f32),
        (1.5, 0.5),
        (-0.5, -1.5),
        (-1.5, 1.5),
        (0.5, 1.0),
    ] {
        let y = height(&physics, 20.0 + dx, z, corner).unwrap() - 50.0;
        assert!((y - dx.min(-z)).abs() < 0.01, "{dx}, {z}: {y}");
    }
    // A ball is as wide as its shortest side: 2 studs.
    let top = height(&physics, 30.0, 0.0, ball).unwrap() - 50.0;
    assert!((top - 1.0).abs() < 0.01, "{top}");
    assert!(height(&physics, 30.0, 1.5, ball).is_none());
    // A cylinder lies along X, as wide as the shorter of Y and Z.
    for x in [-2.9f32, 0.0, 2.9] {
        let top = height(&physics, 40.0 + x, 0.0, cylinder).unwrap() - 50.0;
        assert!((top - 1.0).abs() < 0.01, "{top}");
    }
    assert!(height(&physics, 40.0, 1.5, cylinder).is_none());
    assert!(height(&physics, 43.5, 0.0, cylinder).is_none());

    // The masses `GetMass` gives for plastic parts of these shapes and sizes.
    for (part, mass) in [
        (wedge, 22.4),
        (corner, 14.933),
        (ball, 2.932),
        (cylinder, 13.195),
    ] {
        model.set(part, "Anchored", Value::Bool(false)).unwrap();
        physics.sync(&model);
        let weighed = physics.world().mass(BodyId::Instance(part)).unwrap();
        assert!((weighed - mass).abs() < 0.01 * mass, "{weighed} for {mass}");
    }
}

#[test]
fn a_ball_rests_on_its_round_and_a_cylinder_on_its_side() {
    let (mut model, workspace) = baseplate();
    let ball = part(
        &mut model,
        workspace,
        "Part",
        Some("Ball"),
        CFrame::from_position([0.0, 10.0, 0.0]),
        [4.0, 4.0, 4.0],
        false,
    );
    // On end: the part's X axis turned to point up.
    let upright = CFrame::from_columns(
        [10.0, 10.0, 0.0],
        [0.0, 1.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
    );
    let standing = part(
        &mut model,
        workspace,
        "Part",
        Some("Cylinder"),
        upright,
        [2.0, 2.0, 2.0],
        false,
    );
    let lying = part(
        &mut model,
        workspace,
        "Part",
        Some("Cylinder"),
        CFrame::from_position([20.0, 10.0, 0.0]),
        [6.0, 2.0, 2.0],
        false,
    );
    let mut physics = Physics::new();
    steps(&mut physics, &mut model, 600);
    let y = |id| cframe(&model, id).position[1];
    assert!((y(ball) - 2.0).abs() < 0.05, "ball at {}", y(ball));
    assert!(
        (y(standing) - 1.0).abs() < 0.05,
        "standing at {}",
        y(standing)
    );
    assert!((y(lying) - 1.0).abs() < 0.05, "lying at {}", y(lying));
    // The one on end is still on end.
    assert!(cframe(&model, standing).right_vector()[1].abs() > 0.99);
}

/// A slope: a large anchored wedge, rising towards +Z by 1 in 2.
fn slope(model: &mut DataModel, workspace: InstanceId) -> InstanceId {
    part(
        model,
        workspace,
        "WedgePart",
        None,
        CFrame::from_position([0.0, 10.0, 0.0]),
        [20.0, 20.0, 40.0],
        true,
    )
}

#[test]
fn a_ball_on_a_slope_rolls_down_it_and_an_anchored_one_stays() {
    let (mut model, workspace) = baseplate();
    slope(&mut model, workspace);
    // Over the slope's surface at z = 10, where it is 15 studs high.
    let over = |x: f32| CFrame::from_position([x, 18.0, 10.0]);
    let ball = part(
        &mut model,
        workspace,
        "Part",
        Some("Ball"),
        over(-4.0),
        [2.0; 3],
        false,
    );
    let held = part(
        &mut model,
        workspace,
        "Part",
        Some("Ball"),
        over(4.0),
        [2.0; 3],
        true,
    );
    let mut physics = Physics::new();
    steps(&mut physics, &mut model, 60);
    // Down the slope, which is towards -Z, and turning about X as it goes: rolling.
    let now = cframe(&model, ball).position;
    assert!(now[2] < 8.0 && now[1] < 15.0, "{now:?}");
    let velocity = vector(&model, ball, "AssemblyLinearVelocity");
    let spin = vector(&model, ball, "AssemblyAngularVelocity");
    assert!(velocity[2] < -5.0, "{velocity:?}");
    // Rolling without slipping on a ball of radius 1: the spin about X matches the
    // speed. Down a slope towards -Z it turns the negative way about X.
    let rolling = -spin[0] / length(velocity);
    assert!(
        rolling > 0.8 && rolling < 1.2,
        "spin {spin:?} at {velocity:?}"
    );
    // The anchored one has not moved, and nothing was written to it.
    assert_eq!(cframe(&model, held), over(4.0));
    assert!(!matches!(
        model.get(held, "AssemblyLinearVelocity"),
        Ok(Value::Vector3(v)) if v != [0.0; 3]
    ));

    // It rolls off the slope and away over the baseplate.
    steps(&mut physics, &mut model, 120);
    let now = cframe(&model, ball).position;
    assert!(now[2] < -20.0 && (now[1] - 1.0).abs() < 0.1, "{now:?}");
}

#[test]
fn a_block_dropped_on_a_wedge_slides_down_and_comes_to_rest() {
    let (mut model, workspace) = baseplate();
    slope(&mut model, workspace);
    let block = part(
        &mut model,
        workspace,
        "Part",
        None,
        CFrame::from_position([0.0, 22.0, 10.0]),
        [2.0, 2.0, 2.0],
        false,
    );
    let mut physics = Physics::new();
    steps(&mut physics, &mut model, 90);
    // A slope of 1 in 2 is steeper than plastic's friction of 0.3 holds.
    let now = cframe(&model, block).position;
    assert!(now[2] < 5.0, "{now:?}");
    steps(&mut physics, &mut model, 900);
    let rest = cframe(&model, block).position;
    assert!(rest[2] < -20.0 && (rest[1] - 1.0).abs() < 0.1, "{rest:?}");
    assert!(physics.world().is_asleep(BodyId::Instance(block)));
    assert_eq!(vector(&model, block, "AssemblyLinearVelocity"), [0.0; 3]);
}

#[test]
fn parts_stack() {
    let (mut model, workspace) = baseplate();
    let at = |y: f32| CFrame::from_position([0.0, y, 0.0]);
    let bottom = part(
        &mut model,
        workspace,
        "Part",
        None,
        at(1.0),
        [4.0, 2.0, 4.0],
        false,
    );
    let middle = part(
        &mut model,
        workspace,
        "WedgePart",
        None,
        at(4.0),
        [4.0, 2.0, 4.0],
        false,
    );
    let mut physics = Physics::new();
    steps(&mut physics, &mut model, 300);
    assert!((cframe(&model, bottom).position[1] - 1.0).abs() < 0.05);
    assert!((cframe(&model, middle).position[1] - 3.0).abs() < 0.05);
}

#[test]
fn anchoring_a_part_holds_it_and_unanchoring_lets_it_go() {
    let (mut model, workspace) = baseplate();
    let ball = part(
        &mut model,
        workspace,
        "Part",
        Some("Ball"),
        CFrame::from_position([0.0, 50.0, 0.0]),
        [2.0; 3],
        false,
    );
    let mut physics = Physics::new();
    steps(&mut physics, &mut model, 30);
    let caught = cframe(&model, ball);
    assert!(caught.position[1] < 45.0);
    model.set(ball, "Anchored", Value::Bool(true)).unwrap();
    steps(&mut physics, &mut model, 60);
    assert_eq!(cframe(&model, ball), caught);

    // Let go, it falls from where it was held, from rest.
    model.set(ball, "Anchored", Value::Bool(false)).unwrap();
    steps(&mut physics, &mut model, 1);
    let first = cframe(&model, ball).position[1];
    assert!(
        first < caught.position[1] && first > caught.position[1] - 0.2,
        "{first}"
    );
    steps(&mut physics, &mut model, 300);
    assert!((cframe(&model, ball).position[1] - 1.0).abs() < 0.05);
}

#[test]
fn a_velocity_a_script_sets_moves_a_loose_part() {
    let (mut model, workspace) = baseplate();
    let block = part(
        &mut model,
        workspace,
        "Part",
        None,
        CFrame::from_position([0.0, 1.0, 0.0]),
        [2.0; 3],
        false,
    );
    let mut physics = Physics::new();
    steps(&mut physics, &mut model, 60);
    model
        .set(
            block,
            "AssemblyLinearVelocity",
            Value::Vector3([0.0, 0.0, -20.0]),
        )
        .unwrap();
    steps(&mut physics, &mut model, 6);
    let velocity = vector(&model, block, "AssemblyLinearVelocity");
    assert!(velocity[2] < -10.0, "{velocity:?}");
    assert!(cframe(&model, block).position[2] < -1.0);
    // Friction brings it to rest again.
    steps(&mut physics, &mut model, 120);
    assert_eq!(vector(&model, block, "AssemblyLinearVelocity"), [0.0; 3]);
}
