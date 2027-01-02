//! Each part shape collides as itself, and anchored parts stay while unanchored ones
//! fall, roll, slide and stack. The sizes and masses are the ones Studio's ray casts
//! and `GetMass` give for the same parts.

use placewright_core::value::vector::length;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::{BodyId, Physics, PhysicsWorld};
use placewright_testkit::tree::{self, cframe, vector};

use crate::support::steps;

fn baseplate() -> (DataModel, InstanceId) {
    let mut model = tree::model();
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

    // Let go, it falls from where it was held, as fast as it fell then.
    model.set(ball, "Anchored", Value::Bool(false)).unwrap();
    steps(&mut physics, &mut model, 1);
    let first = caught.position[1] - cframe(&model, ball).position[1];
    assert!((1.5..1.8).contains(&first), "{first}");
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

#[test]
fn a_fixed_part_that_does_not_collide_is_met_from_when_it_does() {
    let mut model = tree::model();
    let workspace = model.create_service("Workspace").unwrap();
    let slab = part(
        &mut model,
        workspace,
        "WedgePart",
        None,
        CFrame::IDENTITY,
        [40.0, 2.0, 40.0],
        true,
    );
    model.set(slab, "CanCollide", Value::Bool(false)).unwrap();
    let at = CFrame::from_position([0.0, 6.0, 0.0]);
    let ball = part(
        &mut model,
        workspace,
        "Part",
        Some("Ball"),
        at,
        [2.0; 3],
        false,
    );
    let mut physics = Physics::new();
    let mut falls = |model: &mut DataModel| {
        model.set(ball, "CFrame", Value::CFrame(at)).unwrap();
        for name in ["AssemblyLinearVelocity", "AssemblyAngularVelocity"] {
            model.set(ball, name, Value::Vector3([0.0; 3])).unwrap();
        }
        for step in 0..60 {
            // One whose size changes at every step is as little in the way.
            let size = [40.0 + step as f32 * 0.01, 2.0, 40.0];
            model.set(slab, "Size", Value::Vector3(size)).unwrap();
            physics.step(model, 1.0 / 60.0);
        }
        let middle = physics.world().center_of_mass(slab.into()).unwrap();
        (cframe(model, ball).position[1] < -5.0, middle)
    };

    let (fell, unmet) = falls(&mut model);
    assert!(fell, "it fell through one that does not collide");
    model.set(slab, "CanCollide", Value::Bool(true)).unwrap();
    let (fell, met) = falls(&mut model);
    assert!(!fell, "it was stopped by one that does");
    let apart = length([0, 1, 2].map(|axis| met[axis] - unmet[axis]));
    assert!(
        apart < 1e-3,
        "its middle is where it was: {unmet:?}, {met:?}"
    );
    model.set(slab, "CanCollide", Value::Bool(false)).unwrap();
    assert!(falls(&mut model).0, "and falls through it again");
}

#[test]
fn a_mesh_that_comes_is_the_shape_of_every_part_that_waits_for_it_and_of_no_other() {
    let mut model = tree::model();
    let workspace = model.create_service("Workspace").unwrap();
    let meshed = |model: &mut DataModel, x: f32, mesh: &str| {
        let at = CFrame::from_position([x, 0.0, 0.0]);
        let part = part(model, workspace, "MeshPart", None, at, [4.0; 3], true);
        let mesh = Value::string(mesh);
        model.set_unchecked(part, "MeshId", mesh).unwrap();
        part
    };
    let near = meshed(&mut model, 0.0, "one");
    let hull = meshed(&mut model, 10.0, "one");
    let fidelity = Value::enum_item("CollisionFidelity", 1);
    model
        .set_unchecked(hull, "CollisionFidelity", fidelity)
        .unwrap();
    let other = meshed(&mut model, 20.0, "two");
    let changed = meshed(&mut model, 30.0, "one");
    let gone = meshed(&mut model, 40.0, "one");
    let mut physics = Physics::new();
    physics.sync(&model);
    model
        .set_unchecked(changed, "MeshId", Value::string("two"))
        .unwrap();
    model.set_parent(gone, None).unwrap();

    // A pyramid: a quarter of the way in from its edge it is half as high as its box.
    let corners = [
        [-1.0, -1.0, -1.0],
        [1.0, -1.0, -1.0],
        [1.0, -1.0, 1.0],
        [-1.0, -1.0, 1.0],
        [0.0, 1.0, 0.0],
    ];
    let triangles = [
        [0, 1, 2],
        [0, 2, 3],
        [0, 4, 1],
        [1, 4, 2],
        [2, 4, 3],
        [3, 4, 0],
    ];
    let shape = placewright_physics::MeshShape {
        corners: &corners,
        triangles: &triangles,
    };
    let pointed = |physics: &mut Physics, model: &DataModel| {
        physics.sync(model);
        [(near, 0.0), (hull, 10.0), (other, 20.0), (changed, 30.0)]
            .map(|(part, x)| height(physics, x + 1.0, 0.0, part).unwrap() < 1.0)
    };
    assert_eq!(pointed(&mut physics, &model), [false; 4]);
    physics.give_mesh(&model, "one", Some(shape));
    assert_eq!(pointed(&mut physics, &model), [true, true, false, false]);
    physics.give_mesh(&model, "two", Some(shape));
    assert_eq!(pointed(&mut physics, &model), [true; 4]);
    assert_eq!(physics.wanted_meshes().count(), 0);
    // One that comes back, and a new one, have it at once.
    model.set_parent(gone, Some(workspace)).unwrap();
    physics.sync(&model);
    assert!(height(&physics, 41.0, 0.0, gone).unwrap() < 1.0);
}
